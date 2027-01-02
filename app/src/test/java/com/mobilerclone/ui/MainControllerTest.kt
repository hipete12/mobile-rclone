package com.mobilerclone.ui

import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.CachedMediaEntry
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.cache.MediaKind
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.CryptSetupRequest
import com.mobilerclone.rclone.EntropyEstimate
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.GeneratedSecret
import com.mobilerclone.rclone.HandleInfo
import com.mobilerclone.rclone.InitResult
import com.mobilerclone.rclone.OAuthStartResult
import com.mobilerclone.rclone.OAuthWaitResult
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RcloneException
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.rclone.StreamRegistration
import com.mobilerclone.rclone.StreamStatus
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.rclone.TransferLimits
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Full in-memory RcloneBackend test double supporting custom endpoints, multiple
 * remotes, nested directories, crypt wrappers, transfers, streaming tokens, and handles.
 */
class FakeRcloneBackend : RcloneBackend {
    val configs = linkedMapOf<String, MutableMap<String, String>>(
        "local" to linkedMapOf("type" to "alias", "remote" to "/storage/emulated/0")
    )
    // remote -> (path -> bytes; null bytes marks a directory)
    val files = linkedMapOf<String, LinkedHashMap<String, ByteArray?>>(
        "local" to linkedMapOf(
            "Documents" to null,
            "Documents/welcome.md" to "# Welcome\nLocal file".toByteArray(),
            "Movies" to null,
            "Movies/demo.mp4" to ByteArray(2048) { it.toByte() },
            "guide.pdf" to ByteArray(512) { (it * 3).toByte() }
        )
    )
    val transfers = mutableListOf<TransferJob>()
    val activeStreams = mutableSetOf<String>()
    val openHandles = linkedMapOf<Long, ByteArray>()
    private var nextHandleId = 1L
    private var nextTxId = 1

    override suspend fun init(vaultPath: String, keypairSeedJson: String, defaultLocalRoot: String): InitResult =
        InitResult("seed-json", securityInfo())

    override suspend fun securityInfo(): SecuritySummary = SecuritySummary(
        vaultKem = "ML-KEM-1024 + X25519",
        vaultAead = "XChaCha20-Poly1305",
        exportKdf = "Argon2id",
        transportTls = "TLS 1.3 X25519MLKEM768",
        remoteCryptCipher = "XSalsa20-Poly1305",
        plaintextOnDisk = false
    )

    override suspend fun supportedBackends(): List<BackendTemplate> = listOf(
        BackendTemplate("s3", "S3 / Custom", "Object Storage"),
        BackendTemplate("webdav", "WebDAV", "Self-Hosted"),
        BackendTemplate("drive", "Google Drive", "Cloud", supportsOAuth = true)
    )

    override suspend fun backendOptions(type: String, provider: String): com.mobilerclone.rclone.BackendSchema =
        com.mobilerclone.rclone.BackendSchema(
            type = type,
            provider = provider,
            providerKey = if (type == "s3") "provider" else if (type == "webdav") "vendor" else "",
            basicOptions = listOf(
                com.mobilerclone.rclone.BackendOptionSpec(name = "endpoint", type = "string"),
                com.mobilerclone.rclone.BackendOptionSpec(name = "force_path_style", type = "bool")
            )
        )

    override suspend fun validateRemote(type: String, params: Map<String, String>): com.mobilerclone.rclone.ValidationResult {
        val errors = linkedMapOf<String, String>()
        val fps = params["force_path_style"]
        if (!fps.isNullOrBlank() && fps != "true" && fps != "false") {
            errors["force_path_style"] = "Invalid bool value"
        }
        return com.mobilerclone.rclone.ValidationResult(
            valid = errors.isEmpty(),
            fieldErrors = errors
        )
    }

    override suspend fun listRemotes(): List<RemoteInfo> = configs.map { (name, cfg) ->
        val typ = cfg["type"].orEmpty()
        val ep = cfg["endpoint"] ?: cfg["url"] ?: ""
        RemoteInfo(
            name = name,
            type = typ,
            targetRemote = cfg["remote"].orEmpty(),
            endpoint = ep,
            isDefaultLocal = name == "local",
            isCrypt = typ == "crypt",
            supportsOAuth = typ in setOf("drive", "onedrive", "dropbox"),
            hasCustomEndpoint = ep.isNotBlank()
        )
    }

    override suspend fun getRemoteConfig(name: String, redactSecrets: Boolean): Map<String, String> =
        configs[name]?.toMap() ?: throw RcloneException("not found")

    override suspend fun saveRemote(name: String, type: String, params: Map<String, String>, obscureKeys: List<String>) {
        val m = linkedMapOf("type" to type)
        m.putAll(params)
        configs[name] = m
        files.putIfAbsent(name, linkedMapOf())
    }

    override suspend fun setupCrypt(request: CryptSetupRequest) {
        configs[request.name] = linkedMapOf(
            "type" to "crypt",
            "remote" to request.targetRemote,
            "filename_encryption" to request.filenameEncryption,
            "directory_name_encryption" to request.directoryNameEncryption.toString(),
            "password" to "obscured:${request.password}"
        )
        files.putIfAbsent(request.name, linkedMapOf())
    }

    override suspend fun deleteRemote(name: String) {
        configs.remove(name)
        files.remove(name)
    }

    override suspend fun testRemote(name: String) {
        if (!configs.containsKey(name)) throw RcloneException("missing remote $name")
    }

    override suspend fun importConf(content: String, merge: Boolean): Int {
        val parsed = RcloneConfigHelper.previewRcloneConf(content)
        if (!merge) {
            val local = configs["local"]
            configs.clear()
            if (local != null) configs["local"] = local
        }
        parsed.forEach { sec ->
            configs[sec.name] = linkedMapOf("type" to sec.type, "endpoint" to sec.endpoint)
            files.putIfAbsent(sec.name, linkedMapOf())
        }
        return parsed.size
    }

    override suspend fun exportConf(): String =
        configs.entries.joinToString("\n\n") { (name, kv) ->
            "[$name]\n" + kv.entries.joinToString("\n") { (k, v) -> "$k = $v" }
        }

    override suspend fun exportPqVault(passphrase: String): String = "PQVAULT:$passphrase:${exportConf()}"

    override suspend fun importPqVault(passphrase: String, vaultB64: String, merge: Boolean): Int {
        val prefix = "PQVAULT:$passphrase:"
        if (!vaultB64.startsWith(prefix)) throw RcloneException("pqvault: authentication failed")
        return importConf(vaultB64.removePrefix(prefix), merge)
    }

    override suspend fun list(remote: String, path: String): List<FileEntry> {
        val map = files[remote] ?: throw RcloneException("remote $remote not found")
        val clean = path.trim('/')
        return map.entries.mapNotNull { (p, data) ->
            val parent = RcloneConfigHelper.parentPath(p)
            if (parent != clean) return@mapNotNull null
            val name = p.substringAfterLast('/')
            val isDir = data == null
            FileEntry(
                name = name,
                path = p,
                size = data?.size?.toLong() ?: 0L,
                mimeType = when {
                    isDir -> "inode/directory"
                    name.endsWith(".mp4") -> "video/mp4"
                    name.endsWith(".pdf") -> "application/pdf"
                    name.endsWith(".md") || name.endsWith(".txt") -> "text/markdown"
                    else -> "application/octet-stream"
                },
                modTimeMillis = 1_700_000_000_000L,
                isDir = isDir
            )
        }
    }

    override suspend fun stat(remote: String, path: String): FileEntry {
        val clean = path.trim('/')
        if (clean.isEmpty()) return FileEntry(remote, "", 0, "inode/directory", 0, true)
        val map = files[remote] ?: throw RcloneException("remote $remote not found")
        if (!map.containsKey(clean)) throw RcloneException("not found: $remote:$clean")
        val data = map[clean]
        val name = clean.substringAfterLast('/')
        return FileEntry(
            name = name,
            path = clean,
            size = data?.size?.toLong() ?: 0L,
            mimeType = if (data == null) "inode/directory" else "application/octet-stream",
            isDir = data == null
        )
    }

    override suspend fun readText(remote: String, path: String, maxBytes: Long): String {
        val bytes = files[remote]?.get(path.trim('/')) ?: throw RcloneException("not found")
        return String(bytes, Charsets.UTF_8)
    }

    override suspend fun writeText(remote: String, path: String, content: String) {
        files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = content.toByteArray(Charsets.UTF_8)
    }

    override suspend fun mkdir(remote: String, path: String) {
        files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = null
    }

    override suspend fun delete(remote: String, path: String, isDir: Boolean) {
        val clean = path.trim('/')
        val map = files[remote] ?: return
        map.remove(clean)
        if (isDir) {
            map.keys.filter { it.startsWith("$clean/") }.forEach { map.remove(it) }
        }
    }

    override suspend fun rename(remote: String, oldPath: String, newPath: String, isDir: Boolean) {
        val map = files[remote] ?: return
        val data = map.remove(oldPath.trim('/'))
        map[newPath.trim('/')] = data
        val inside = map.keys.filter { isDir && it.startsWith(oldPath.trim('/') + "/") }
        for (path in inside) map[newPath.trim('/') + path.removePrefix(oldPath.trim('/'))] = map.remove(path)
    }

    override suspend fun copy(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean) {
        val data = files[srcRemote]?.get(srcPath.trim('/'))
        val target = files.getOrPut(dstRemote) { linkedMapOf() }
        target[dstPath.trim('/')] = data?.copyOf()
        val inside = files[srcRemote].orEmpty().filterKeys { isDir && it.startsWith(srcPath.trim('/') + "/") }
        for ((path, bytes) in inside) target[dstPath.trim('/') + path.removePrefix(srcPath.trim('/'))] = bytes?.copyOf()
    }

    override suspend fun move(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean) {
        copy(srcRemote, srcPath, dstRemote, dstPath, isDir)
        delete(srcRemote, srcPath, isDir)
    }

    override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long =
        files[remote]?.get(path.trim('/'))?.size?.toLong() ?: 0L

    override suspend fun uploadLocal(localPath: String, remote: String, path: String) {
        files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = "uploaded".toByteArray()
    }

    override suspend fun registerStream(remote: String, path: String): StreamRegistration {
        val entry = stat(remote, path)
        val token = "tok-${activeStreams.size + 1}"
        activeStreams.add(token)
        return StreamRegistration(
            token = token,
            url = "http://127.0.0.1:45123/stream/$token/${entry.name}",
            mimeType = "video/mp4",
            size = entry.size,
            fileName = entry.name
        )
    }

    override suspend fun streamStatus(token: String) = StreamStatus(
        known = token in activeStreams, activeRequests = 1, loaded = listOf(listOf(0, 2)), size = 4
    )

    override suspend fun revokeStream(token: String) {
        activeStreams.remove(token)
    }

    override suspend fun openHandle(remote: String, path: String): HandleInfo {
        val data = files[remote]?.get(path.trim('/')) ?: throw RcloneException("not found")
        val id = nextHandleId++
        openHandles[id] = data
        return HandleInfo(id, data.size.toLong(), "application/pdf", path.substringAfterLast('/'))
    }

    override fun readHandleBytesSync(handleId: Long, offset: Long, length: Int): ByteArray? {
        val data = openHandles[handleId] ?: return null
        if (offset >= data.size) return ByteArray(0)
        val end = minOf(data.size, (offset + length).toInt())
        return data.copyOfRange(offset.toInt(), end)
    }

    override suspend fun closeHandle(handleId: Long) {
        openHandles.remove(handleId)
    }

    override suspend fun startTransfer(
        operation: String,
        srcRemote: String,
        srcPath: String,
        dstRemote: String,
        dstPath: String,
        isDir: Boolean
    ): TransferJob {
        if (operation == "copy") copy(srcRemote, srcPath, dstRemote, dstPath, isDir)
        else move(srcRemote, srcPath, dstRemote, dstPath, isDir)
        val job = TransferJob(
            id = "tx-${nextTxId++}",
            operation = operation,
            srcRemote = srcRemote,
            srcPath = srcPath,
            dstRemote = dstRemote,
            dstPath = dstPath,
            isDir = isDir,
            status = "completed"
        )
        transfers.add(0, job)
        return job
    }

    override suspend fun getTransfer(id: String): TransferJob =
        transfers.first { it.id == id }

    override suspend fun listTransfers(): List<TransferJob> = transfers.toList()

    override suspend fun cancelTransfer(id: String): Boolean = true

    override suspend fun clearFinishedTransfers() {
        transfers.removeAll { it.status != "running" }
    }

    override suspend fun generateSecret(bits: Int): GeneratedSecret =
        GeneratedSecret("CSPRNG_${bits}_BITS_SECRET", bits, bits.toDouble())

    override suspend fun estimateEntropy(password: String): EntropyEstimate =
        EntropyEstimate(password.length * 6.0, password.length * 3.0)

    override suspend fun oauthStart(
        port: Int,
        authEndpoint: String,
        clientId: String,
        scope: String,
        extraParams: Map<String, String>
    ): OAuthStartResult = OAuthStartResult(
        authUrl = "$authEndpoint?client_id=$clientId&redirect_uri=http://127.0.0.1:$port/",
        redirectUri = "http://127.0.0.1:$port/",
        state = "test-state"
    )

    override suspend fun oauthWait(timeoutSeconds: Int): OAuthWaitResult =
        OAuthWaitResult(code = "oauth-code-xyz", state = "test-state")

    override suspend fun oauthClose() {}
}

@OptIn(ExperimentalCoroutinesApi::class)
class MainControllerTest {
    @Test
    fun chosenFoldersTakePartAndStayChosenWhenTheyAreRenamedOrMoved() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        fake.configs["drive"] = linkedMapOf("type" to "drive")
        fake.files["drive"] = linkedMapOf("Trip" to null, "Trip/day 1" to null, "Old" to null)
        var saved = MediaCacheConfig()
        val controller = MainController(fake, dispatcher = dispatcher, onMediaCacheConfigChanged = { saved = it })
        controller.start()
        advanceUntilIdle()
        controller.openRemote("drive")
        advanceUntilIdle()
        fun state() = controller.state.value
        fun entry(name: String) = state().entries.first { it.name == name }
        assertFalse(state().cachesFolder("Trip"))

        controller.chooseFolder("Trip/day 1", true)
        controller.chooseFolder("Trip/day 1", true)
        assertEquals(listOf(CacheLocation("drive", "Trip/day 1")), saved.locations)
        assertTrue(state().cachesFolder("Trip/day 1/x") && !state().cachesFolder("Trip") && !state().cachesFolder("Old"))

        controller.renameEntry(entry("Trip"), "Oslo")
        advanceUntilIdle()
        assertEquals(listOf(CacheLocation("drive", "Oslo/day 1")), saved.locations)

        controller.copySelectionToClipboard(ClipboardMode.CUT, entry("Oslo"))
        controller.openRemote("drive", "Old")
        advanceUntilIdle()
        controller.pasteClipboardHere()
        advanceUntilIdle()
        assertEquals(listOf(CacheLocation("drive", "Old/Oslo/day 1")), saved.locations)

        controller.chooseFolder("Old/Oslo/day 1", false)
        assertEquals(emptyList<CacheLocation>(), saved.locations)
        controller.dispose()
    }

    @Test
    fun theAppStartsWithTheRemoteThatWasOpenLast() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        fake.configs["drive"] = linkedMapOf("type" to "drive")
        fake.files["drive"] = linkedMapOf("Trip" to null, "Trip/a.txt" to "a".toByteArray())
        var saved: String? = null
        fun restarted() = MainController(fake, dispatcher = dispatcher, lastRemote = saved, onRemoteOpened = { saved = it })
            .also { it.start(); advanceUntilIdle() }

        val first = restarted()
        assertEquals("local", first.state.value.currentRemote)
        first.openRemote("drive", "Trip")
        advanceUntilIdle()
        first.dispose()

        val second = restarted()
        second.state.value.run {
            assertEquals("drive", currentRemote)
            assertEquals("", currentPath)
            assertEquals(listOf("Trip"), entries.map { it.name })
        }
        // There and back again.
        second.openRemote("local")
        advanceUntilIdle()
        second.openRemote("drive")
        advanceUntilIdle()
        assertEquals("drive", saved)
        second.dispose()

        fake.configs -= "drive"
        val third = restarted()
        assertEquals("local", third.state.value.currentRemote)
        assertNull(third.state.value.errorMessage)
        third.dispose()
    }

    @Test
    fun startupCustomRemoteCryptAndCrossRemoteCopyMove() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        val controller = MainController(fake, dispatcher = dispatcher)

        controller.start()
        advanceUntilIdle()

        assertFalse(controller.state.value.isInitializing)
        assertEquals("local", controller.state.value.currentRemote)
        assertTrue(controller.state.value.security.vaultKem.contains("ML-KEM-1024"))

        // Reject malformed custom endpoint URL
        controller.saveRemote(
            name = "bad-s3",
            type = "s3",
            params = mapOf("endpoint" to "ftp://invalid-scheme"),
            obscureKeys = emptyList()
        )
        advanceUntilIdle()
        assertNotNull(controller.state.value.errorMessage)
        assertFalse(fake.configs.containsKey("bad-s3"))

        // Reject invalid typed option (e.g. non-boolean force_path_style)
        controller.clearMessages()
        controller.saveRemote(
            name = "bad-bool-s3",
            type = "s3",
            params = mapOf("force_path_style" to "maybe"),
            obscureKeys = emptyList()
        )
        advanceUntilIdle()
        assertNotNull(controller.state.value.errorMessage)
        assertFalse(fake.configs.containsKey("bad-bool-s3"))

        // Save valid custom S3 endpoint remote
        controller.saveRemote(
            name = "custom-minio",
            type = "s3",
            params = mapOf(
                "provider" to "Other",
                "endpoint" to "http://127.0.0.1:19000",
                "access_key_id" to "ak",
                "secret_access_key" to "sk"
            ),
            obscureKeys = emptyList()
        )
        advanceUntilIdle()
        assertTrue(controller.state.value.remotes.any { it.name == "custom-minio" && it.hasCustomEndpoint })

        // Wrap custom S3 remote with a crypt remote
        controller.setupCryptRemote(
            CryptSetupRequest(
                name = "minio-crypt",
                targetRemote = "custom-minio:vault",
                password = "pq-strong-secret-512"
            )
        )
        advanceUntilIdle()
        assertTrue(controller.state.value.remotes.any { it.name == "minio-crypt" && it.isCrypt })

        // Navigate into Documents on local, copy welcome.md, switch to minio-crypt, and paste!
        controller.navigateToPath("Documents")
        advanceUntilIdle()
        val welcome = controller.state.value.entries.first { it.name == "welcome.md" }
        controller.copySelectionToClipboard(ClipboardMode.COPY, welcome)
        assertEquals(1, controller.state.value.clipboard?.items?.size)

        controller.openRemote("minio-crypt", "")
        advanceUntilIdle()
        controller.pasteClipboardHere()
        advanceUntilIdle()

        assertEquals(1, controller.state.value.transfers.size)
        assertEquals("# Welcome\nLocal file", fake.readText("minio-crypt", "welcome.md"))

        // Create and save a brand-new note inside the encrypted remote
        controller.createNewTextFile("secrets.txt")
        controller.updateEditorContent("Encrypted note content")
        assertTrue(controller.state.value.editorDoc?.isDirty == true)
        controller.saveEditorDocument(closeAfterSave = true)
        advanceUntilIdle()

        assertNull(controller.state.value.editorDoc)
        assertEquals("Encrypted note content", fake.readText("minio-crypt", "secrets.txt"))

        controller.dispose()
    }

    @Test
    fun mediaStreamingProxyContentAndOAuthEvents() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val collectorDispatcher = kotlinx.coroutines.test.UnconfinedTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        val controller = MainController(fake, dispatcher = dispatcher, initialUseBuiltinVideoPlayer = false)

        val receivedEvents = mutableListOf<UiEvent>()
        val collectJob = launch(collectorDispatcher) {
            controller.events.collect { receivedEvents += it }
        }

        controller.start()
        advanceUntilIdle()

        // Tapping .mp4 emits OpenStreamUrl with localhost HTTP stream (no full download)
        controller.navigateToPath("Movies")
        advanceUntilIdle()
        val mp4 = controller.state.value.entries.first { it.name == "demo.mp4" }

        controller.openFile(mp4)
        advanceUntilIdle()

        val streamEvent = receivedEvents.filterIsInstance<UiEvent.OpenStreamUrl>().lastOrNull()
        assertNotNull(streamEvent)
        assertTrue(streamEvent!!.registration.url.startsWith("http://127.0.0.1:"))
        assertEquals(1, fake.activeStreams.size)

        controller.stopActiveStream()
        advanceUntilIdle()
        assertEquals(0, fake.activeStreams.size)

        // Navigate back up and open PDF via seekable ProxyFileDescriptor ContentProvider
        assertTrue(controller.navigateUp())
        advanceUntilIdle()
        val pdf = controller.state.value.entries.first { it.name == "guide.pdf" }

        controller.openFile(pdf)
        advanceUntilIdle()
        val proxyEvent = receivedEvents.filterIsInstance<UiEvent.OpenProxyContent>().lastOrNull()
        assertEquals("guide.pdf", proxyEvent?.entry?.name)

        // Forced Download & Open strategy emits DownloadAndOpen
        controller.openFile(pdf, forcedStrategy = OpenStrategy.DOWNLOAD_CACHE)
        advanceUntilIdle()
        val dlEvent = receivedEvents.filterIsInstance<UiEvent.DownloadAndOpen>().lastOrNull()
        assertEquals("guide.pdf", dlEvent?.entry?.name)

        // In-app OAuth2 flow launches Chrome Custom Tabs and captures auth code
        var capturedCode = ""
        controller.startOAuthFlow(
            provider = "drive",
            authEndpoint = "https://accounts.google.com/o/oauth2/auth",
            clientId = "custom-client",
            scopeStr = "drive"
        ) { code -> capturedCode = code }
        advanceUntilIdle()

        val oauthEvent = receivedEvents.filterIsInstance<UiEvent.LaunchOAuthBrowser>().lastOrNull()
        assertNotNull(oauthEvent)
        assertTrue(oauthEvent!!.authUrl.contains("redirect_uri=http://127.0.0.1:53682/"))
        assertEquals("oauth-code-xyz", capturedCode)

        collectJob.cancel()
        controller.dispose()
    }

    @Test
    fun importConfPqVaultSearchSortRenameAndDelete() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        val controller = MainController(fake, dispatcher = dispatcher)

        controller.start()
        advanceUntilIdle()

        // Import custom multi-endpoint rclone.conf
        val customConf = """
            [lab-s3]
            type = s3
            endpoint = http://127.0.0.1:9000

            [lab-dav]
            type = webdav
            url = https://dav.lab.internal/files/
        """.trimIndent()
        controller.importRcloneConf(customConf, merge = true)
        advanceUntilIdle()
        assertTrue(controller.state.value.remotes.any { it.name == "lab-s3" })
        assertTrue(controller.state.value.remotes.any { it.name == "lab-dav" })
        assertTrue(controller.state.value.remotes.any { it.name == "local" })

        // Export PQ vault and verify wrong passphrase produces clean error, right passphrase succeeds
        val exportedVault = fake.exportPqVault("strong-pq-pass")
        controller.importPqVault("wrong-pass", exportedVault, merge = true)
        advanceUntilIdle()
        assertNotNull(controller.state.value.errorMessage)

        controller.clearMessages()
        controller.importPqVault("strong-pq-pass", exportedVault, merge = true)
        advanceUntilIdle()
        assertNull(controller.state.value.errorMessage)

        // Create folder, rename file, filter with searchQuery, sort descending, and delete
        controller.createFolder("Projects")
        advanceUntilIdle()
        assertTrue(controller.state.value.entries.any { it.name == "Projects" && it.isDir })

        controller.setSearchQuery("guide")
        assertEquals(listOf("guide.pdf"), controller.state.value.visibleEntries.map { it.name })
        controller.setSearchQuery("")

        controller.setSortOrder(SortOrder.NAME_DESC)
        val dirNamesDesc = controller.state.value.visibleEntries.filter { it.isDir }.map { it.name }
        assertEquals(listOf("Projects", "Movies", "Documents"), dirNamesDesc)

        val pdf = controller.state.value.entries.first { it.name == "guide.pdf" }
        controller.renameEntry(pdf, "manual.pdf")
        advanceUntilIdle()
        val renamed = controller.state.value.entries.first { it.name == "manual.pdf" }
        controller.deleteEntries(listOf(renamed))
        advanceUntilIdle()
        assertFalse(controller.state.value.entries.any { it.name == "manual.pdf" })

        controller.dispose()
    }

    @Test
    fun alwaysChooseFlagAndBatchLocalFolderFileUpload() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val collectorDispatcher = kotlinx.coroutines.test.UnconfinedTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        fake.files["local"]!!["pic.jpg"] = ByteArray(1024) { 1 }
        val controller = MainController(
            fake,
            dispatcher = dispatcher,
            initialUseBuiltinImageViewer = false
        )

        val receivedEvents = mutableListOf<UiEvent>()
        val collectJob = launch(collectorDispatcher) {
            controller.events.collect { receivedEvents += it }
        }

        controller.start()
        advanceUntilIdle()

        // Default tap on image uses DOWNLOAD_CACHE with alwaysChoose=false (enables Android Always/Just once)
        val pic = FileEntry("pic.jpg", "pic.jpg", 1024, "image/jpeg")
        controller.openFile(pic)
        advanceUntilIdle()
        val defaultOpen = receivedEvents.filterIsInstance<UiEvent.DownloadAndOpen>().last()
        assertFalse(defaultOpen.alwaysChoose)

        // Explicit "Open with…" sets alwaysChoose=true
        controller.openFile(pic, alwaysChoose = true)
        advanceUntilIdle()
        val chooserOpen = receivedEvents.filterIsInstance<UiEvent.DownloadAndOpen>().last()
        assertTrue(chooserOpen.alwaysChoose)

        // Create target crypt remote and batch-upload both a folder AND a file from local storage
        controller.setupCryptRemote(
            CryptSetupRequest(name = "vault", targetRemote = "local:enc", password = "pq-password-256")
        )
        advanceUntilIdle()
        controller.openRemote("vault", "uploads")
        advanceUntilIdle()

        val toUpload = listOf(
            FileEntry("Documents", "Documents", 0, "inode/directory", isDir = true),
            FileEntry("pic.jpg", "pic.jpg", 1024, "image/jpeg", isDir = false)
        )
        controller.uploadLocalEntries(toUpload)
        advanceUntilIdle()

        val txEvent = receivedEvents.filterIsInstance<UiEvent.TransfersStarted>().lastOrNull()
        assertEquals(2, txEvent?.count)
        assertTrue(fake.transfers.any { it.srcRemote == "local" && it.srcPath == "Documents" && it.dstRemote == "vault" && it.dstPath == "uploads/Documents" && it.isDir })
        assertTrue(fake.transfers.any { it.srcRemote == "local" && it.srcPath == "pic.jpg" && it.dstRemote == "vault" && it.dstPath == "uploads/pic.jpg" && !it.isDir })

        collectJob.cancel()
        controller.dispose()
    }

    @Test
    fun gridViewEntryConfigurationPersistenceAndNavigation() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        fake.files["local"]!!["Photos"] = null
        fake.files["local"]!!["Photos/beach.jpg"] = ByteArray(4096) { 7 }
        fake.files["local"]!!["Photos/notes.txt"] = "caption".toByteArray()

        val savedConfigs = mutableListOf<GridViewConfig>()
        val controller = MainController(
            backend = fake,
            dispatcher = dispatcher,
            initialGridConfig = GridViewConfig(columns = 99, spacingDp = -5, showLabels = false),
            onGridConfigChanged = { savedConfigs += it }
        )

        // Initial config is clamped cleanly while starting in LIST mode
        assertEquals(ExplorerViewMode.LIST, controller.state.value.viewMode)
        assertEquals(GridViewConfig.MAX_COLUMNS, controller.state.value.gridConfig.columns)
        assertEquals(GridViewConfig.MIN_SPACING_DP, controller.state.value.gridConfig.spacingDp)
        assertFalse(controller.state.value.gridConfig.showLabels)

        controller.start()
        advanceUntilIdle()

        // Cannot enable fullscreen while in LIST mode
        controller.setGridFullScreen(true)
        assertFalse(controller.state.value.isGridFullScreen)

        // Enter grid view directly in fullscreen mode
        controller.enterGridView(GridViewConfig(columns = 4, spacingDp = 12, showLabels = true), fullScreen = true)
        assertEquals(ExplorerViewMode.GRID, controller.state.value.viewMode)
        assertTrue(controller.state.value.isGridFullScreen)
        assertEquals(GridViewConfig(columns = 4, spacingDp = 12, showLabels = true), controller.state.value.gridConfig)
        assertEquals(1, savedConfigs.size)
        assertEquals(4, savedConfigs.last().columns)
        assertEquals(12, savedConfigs.last().spacingDp)

        // Navigating into a folder automatically exits grid view & fullscreen while preserving remembered grid settings
        val photosDir = controller.state.value.entries.first { it.name == "Photos" }
        controller.openFile(photosDir)
        advanceUntilIdle()
        assertEquals("Photos", controller.state.value.currentPath)
        assertEquals(ExplorerViewMode.LIST, controller.state.value.viewMode)
        assertFalse(controller.state.value.isGridFullScreen)
        assertEquals(4, controller.state.value.gridConfig.columns)
        assertEquals(2, controller.state.value.entries.size)

        // Re-entering grid view uses the remembered settings directly; toggling fullscreen & switching tabs resets fullscreen cleanly
        controller.enterGridView(controller.state.value.gridConfig, fullScreen = true)
        assertTrue(controller.state.value.isGridFullScreen)
        controller.toggleGridFullScreen()
        assertFalse(controller.state.value.isGridFullScreen)
        controller.toggleGridFullScreen()
        assertTrue(controller.state.value.isGridFullScreen)
        controller.selectTab(AppTab.REMOTES)
        assertFalse(controller.state.value.isGridFullScreen)
        controller.selectTab(AppTab.EXPLORER)
        controller.setGridFullScreen(true)
        assertTrue(controller.state.value.isGridFullScreen)

        // Updating grid config while inside grid view clamps out-of-range values & persists
        controller.updateGridConfig(GridViewConfig(columns = 0, spacingDp = 64, showLabels = false))
        assertEquals(ExplorerViewMode.GRID, controller.state.value.viewMode)
        assertEquals(GridViewConfig.MIN_COLUMNS, controller.state.value.gridConfig.columns)
        assertEquals(GridViewConfig.MAX_SPACING_DP, controller.state.value.gridConfig.spacingDp)
        assertFalse(controller.state.value.gridConfig.showLabels)
        assertEquals(3, savedConfigs.size)

        // Exiting grid view returns to LIST mode, exits fullscreen, and remembers last GridViewConfig
        controller.exitGridView()
        assertEquals(ExplorerViewMode.LIST, controller.state.value.viewMode)
        assertFalse(controller.state.value.isGridFullScreen)
        assertEquals(GridViewConfig.MIN_COLUMNS, controller.state.value.gridConfig.columns)
        assertEquals(GridViewConfig.MAX_SPACING_DP, controller.state.value.gridConfig.spacingDp)

        controller.dispose()
    }

    @Test
    fun mediaCacheHidesImgFolderAutoSyncsAndRespectsPreferCachedVsForceOriginal() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val collectorDispatcher = kotlinx.coroutines.test.UnconfinedTestDispatcher(testScheduler)
        val workRoot = java.nio.file.Files.createTempDirectory("ctrl_cache_test").toFile()
        try {
            val fake = FakeRcloneBackend()
            fake.files["cloud"] = linkedMapOf()
            fake.files["cloud"]!!["Album"] = null
            fake.files["cloud"]!!["Album/shot.jpg"] = ByteArray(4096) { 5 }
            fake.files["cloud"]!!["Album/.img"] = null

            val mockCompressor = object : com.mobilerclone.cache.MediaCompressionEngine {
                override suspend fun compressImage(
                    sourceFile: java.io.File,
                    destFile: java.io.File,
                    algorithm: com.mobilerclone.cache.ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): com.mobilerclone.cache.CompressedOutput {
                    destFile.writeBytes(ByteArray(256) { 1 })
                    return com.mobilerclone.cache.CompressedOutput(destFile, 256L, algorithm.mimeType)
                }

                override suspend fun extractVideoPoster(
                    sourceFileOrUrl: String,
                    isHttpUrl: Boolean,
                    destFile: java.io.File,
                    imageAlgorithm: com.mobilerclone.cache.ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): com.mobilerclone.cache.CompressedOutput? = null

                override suspend fun compressVideo(
                    sourceFile: java.io.File,
                    destFile: java.io.File,
                    algorithm: com.mobilerclone.cache.VideoCompressionAlgorithm,
                    qualityPercent: Int,
                    maxWidthPx: Int
                ): com.mobilerclone.cache.CompressedOutput = error("unused")
            }

            // Override downloadLocal/uploadLocal on a tiny wrapper so FakeRcloneBackend handles file bytes
            val ioBackend = object : RcloneBackend by fake {
                override suspend fun list(remote: String, path: String): List<FileEntry> {
                    return fake.list(remote, path).map { e ->
                        if (e.name.endsWith(".jpg")) e.copy(mimeType = "image/jpeg") else e
                    }
                }

                override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
                    val bytes = fake.files[remote]?.get(path.trim('/')) ?: ByteArray(0)
                    java.io.File(destLocalPath).apply { parentFile?.mkdirs(); writeBytes(bytes) }
                    return bytes.size.toLong()
                }

                override suspend fun uploadLocal(localPath: String, remote: String, path: String) {
                    fake.files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = java.io.File(localPath).readBytes()
                }
            }

            val cacheMgr = com.mobilerclone.cache.FolderMediaCacheManager(
                backend = ioBackend,
                compressor = mockCompressor,
                workRootDir = workRoot,
                ioDispatcher = dispatcher
            )
            val savedConfigs = mutableListOf<com.mobilerclone.cache.MediaCacheConfig>()
            val controller = MainController(
                backend = ioBackend,
                dispatcher = dispatcher,
                mediaCacheManager = cacheMgr,
                initialMediaCacheConfig = com.mobilerclone.cache.MediaCacheConfig(
                    enabled = true,
                    locations = listOf(CacheLocation("cloud")),
                    preferCachedWhenOpening = true,
                    showHiddenCacheFolders = false
                ),
                onMediaCacheConfigChanged = { savedConfigs += it },
                initialUseBuiltinImageViewer = false
            )

            val receivedEvents = mutableListOf<UiEvent>()
            val collectJob = launch(collectorDispatcher) { controller.events.collect { receivedEvents += it } }

            controller.start()
            advanceUntilIdle()
            controller.openRemote("cloud", "Album")
            advanceUntilIdle()

            // .img folder is hidden in visibleEntries by default
            assertFalse(controller.state.value.visibleEntries.any { it.name == ".img" })
            // Manifest was auto-synced on folder open!
            assertTrue(controller.state.value.currentFolderCacheManifest.entries.containsKey("shot.jpg"))

            // Normal tap opens cached .img version when preferCachedWhenOpening = true
            val shot = controller.state.value.visibleEntries.first { it.name == "shot.jpg" }
            controller.openFile(shot)
            advanceUntilIdle()
            val cachedOpen = receivedEvents.filterIsInstance<UiEvent.DownloadAndOpen>().last()
            assertEquals("Album/.img/shot.jpg.webp", cachedOpen.entry.path)

            // Explicit forceOriginal = true opens the untouched original
            controller.openFile(shot, forceOriginal = true)
            advanceUntilIdle()
            val origOpen = receivedEvents.filterIsInstance<UiEvent.DownloadAndOpen>().last()
            assertEquals("Album/shot.jpg", origOpen.entry.path)

            // Toggling showHiddenCacheFolders reveals .img
            controller.updateMediaCacheConfig(controller.state.value.mediaCacheConfig.copy(showHiddenCacheFolders = true))
            advanceUntilIdle()
            assertTrue(controller.state.value.visibleEntries.any { it.name == ".img" })
            assertEquals(1, savedConfigs.size)

            collectJob.cancel()
            controller.dispose()
            cacheMgr.backgroundScheduler.shutdown()
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun `leaving a streamed video stops the stream and deletes its download`() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val openCache = java.nio.file.Files.createTempDirectory("open_cache").toFile()
        val fake = FakeRcloneBackend()
        var stopped = 0
        val controller = MainController(
            fake, dispatcher = dispatcher, openCacheDir = openCache, onStreamStopped = { stopped++ },
            initialUseBuiltinVideoPlayer = false
        )
        controller.start()
        advanceUntilIdle()
        controller.navigateToPath("Movies")
        advanceUntilIdle()
        val video = controller.state.value.entries.first { it.name == "demo.mp4" }
        val remote = controller.state.value.currentRemote
        val download = java.io.File(openCache, RcloneConfigHelper.cacheKeyFileName(remote, video))
        val waitForDelete = {
            val deadline = System.currentTimeMillis() + 5000
            while (download.exists() && System.currentTimeMillis() < deadline) Thread.sleep(5)
            assertFalse(download.exists())
        }

        download.writeText("loaded earlier")
        controller.openFile(video)
        advanceUntilIdle()
        controller.stopActiveStream(silent = true)
        assertEquals(null, controller.state.value.activeStream)
        advanceUntilIdle()
        assertEquals(0, fake.activeStreams.size)
        assertEquals(1, stopped)
        waitForDelete()

        // The same when the notification or the player ends the stream.
        controller.openFile(video)
        advanceUntilIdle()
        download.writeText("loaded again")
        controller.onStreamEnded("another stream")
        assertEquals(1, stopped)
        controller.onStreamEnded(controller.state.value.activeStream!!.token)
        advanceUntilIdle()
        assertEquals(null, controller.state.value.activeStream)
        assertEquals(2, stopped)
        waitForDelete()
        controller.dispose()
        openCache.deleteRecursively()
    }

    @Test
    fun `built-in player streams the original or the small copy and ends each stream`() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeRcloneBackend()
        var saved: Boolean? = null
        val controller = MainController(
            fake, dispatcher = dispatcher, onUseBuiltinVideoPlayerChanged = { saved = it },
            initialMediaCacheConfig = MediaCacheConfig(enabled = true, preferCachedVideos = true)
        )
        controller.start()
        advanceUntilIdle()
        controller.navigateToPath("Movies")
        advanceUntilIdle()
        val video = controller.state.value.entries.first { it.name == "demo.mp4" }

        // Closed before the stream is ready: nothing stays behind.
        controller.openFile(video)
        assertEquals(video, controller.state.value.videoPlayer?.source)
        controller.closeVideoPlayer()
        advanceUntilIdle()
        assertEquals(null, controller.state.value.videoPlayer)
        assertEquals(0, fake.activeStreams.size)

        controller.openFile(video)
        runCurrent()
        val stream = controller.state.value.videoPlayer!!.stream!!
        assertEquals(stream, controller.state.value.activeStream)
        assertEquals(listOf(stream.token), fake.activeStreams.toList())
        advanceTimeBy(1_100)
        assertEquals(listOf(0f..0.5f), controller.state.value.videoPlayer!!.loaded)

        // There is no copy yet, so there is nothing to switch to.
        controller.switchVideoCopy(small = true, positionMs = 42_000)
        runCurrent()
        assertEquals(stream, controller.state.value.videoPlayer!!.stream)
        assertEquals(video, controller.state.value.videoPlayer!!.source)

        controller.closeVideoPlayer()
        advanceUntilIdle()
        assertEquals(null, controller.state.value.activeStream)
        assertEquals(0, fake.activeStreams.size)

        // Turned off, or for another app: streamed to that app as before.
        controller.openFile(video, alwaysChoose = true)
        advanceUntilIdle()
        assertEquals(null, controller.state.value.videoPlayer)
        assertEquals(1, fake.activeStreams.size)
        controller.setUseBuiltinVideoPlayer(false)
        assertEquals(false, saved)
        controller.openFile(video)
        advanceUntilIdle()
        assertEquals(null, controller.state.value.videoPlayer)
        controller.dispose()
    }

    @Test
    fun `transfer job reports progress fraction, speed formatting, ETA, and upload operation tag`() = runTest {
        val runningJob = TransferJob(
            id = "tx-up-1",
            operation = "upload",
            srcRemote = "local",
            srcPath = "video.mp4",
            dstRemote = "minio_s3",
            dstPath = "backups/video.mp4",
            isDir = false,
            status = "running",
            totalBytes = 100L * 1024L * 1024L,
            transferredBytes = 25L * 1024L * 1024L,
            speedBytesPerSec = 5.0 * 1024.0 * 1024.0
        )
        assertEquals(0.25f, runningJob.progressFraction ?: -1f, 0.001f)
        assertEquals(15L, runningJob.etaSeconds)
        assertEquals("5.0 MB/s", RcloneConfigHelper.formatSpeed(runningJob.speedBytesPerSec))
        assertEquals("15s", RcloneConfigHelper.formatDuration(15L))
        assertEquals("2m 5s", RcloneConfigHelper.formatDuration(125L))

        val unknownSizeJob = runningJob.copy(totalBytes = 0L, speedBytesPerSec = 0.0)
        assertEquals(null, unknownSizeJob.progressFraction)
        assertEquals(null, unknownSizeJob.etaSeconds)
        assertEquals("", RcloneConfigHelper.formatSpeed(0.0))

        // Verify uploadLocalEntries tags remote uploads as operation = "upload"
        val backend = FakeRcloneBackend()
        val controller = MainController(
            backend = backend,
            dispatcher = StandardTestDispatcher(testScheduler)
        )
        controller.start()
        advanceUntilIdle()
        controller.openRemote("minio_s3", "backups")
        advanceUntilIdle()

        val localFile = FileEntry("photo.jpg", "DCIM/photo.jpg", 4096, "image/jpeg", 0L, false)
        controller.uploadLocalEntries(listOf(localFile))
        advanceUntilIdle()

        val recorded = controller.state.value.transfers.firstOrNull { it.dstPath == "backups/photo.jpg" }
        assertTrue(recorded != null && recorded.operation == "upload")
        controller.dispose()
    }

    @Test
    fun `grid view orders pictures at top before videos folders and other files`() = runTest {
        val backend = FakeRcloneBackend()
        backend.files["local"]!!["AlbumFolder"] = null
        backend.files["local"]!!["notes.md"] = "hello".toByteArray()
        backend.files["local"]!!["clip.mp4"] = ByteArray(100)
        backend.files["local"]!!["z_photo.png"] = ByteArray(100)
        backend.files["local"]!!["a_photo.jpg"] = ByteArray(100)

        val controller = MainController(
            backend = backend,
            dispatcher = StandardTestDispatcher(testScheduler)
        )
        controller.start()
        advanceUntilIdle()

        // List View keeps folders first
        assertEquals(ExplorerViewMode.LIST, controller.state.value.viewMode)
        val listNames = controller.state.value.visibleEntries.map { it.name }
        assertEquals(
            listOf("AlbumFolder", "Documents", "Movies", "a_photo.jpg", "clip.mp4", "guide.pdf", "notes.md", "z_photo.png"),
            listNames
        )

        // Grid View puts pictures at the top, followed by videos, folders, and other files
        controller.enterGridView(GridViewConfig())
        val gridNames = controller.state.value.visibleEntries.map { it.name }
        assertEquals(
            listOf("a_photo.jpg", "z_photo.png", "clip.mp4", "AlbumFolder", "Documents", "Movies", "guide.pdf", "notes.md"),
            gridNames
        )
        controller.dispose()
    }

    @Test
    fun `clicking image opens builtin image viewer by default and respects configurable opt-out`() = runTest {
        val backend = FakeRcloneBackend()
        backend.files["local"]!!["b_second.png"] = ByteArray(150)
        backend.files["local"]!!["a_first.jpg"] = ByteArray(120)
        backend.files["local"]!!["doc.txt"] = "note".toByteArray()

        var persistedViewerPref: Boolean? = null
        val controller = MainController(
            backend = backend,
            dispatcher = StandardTestDispatcher(testScheduler),
            initialUseBuiltinImageViewer = true,
            onUseBuiltinImageViewerChanged = { persistedViewerPref = it }
        )
        val collectorDispatcher = StandardTestDispatcher(testScheduler)
        val events = mutableListOf<UiEvent>()
        val collectJob = launch(collectorDispatcher) { controller.events.collect { events += it } }

        controller.start()
        advanceUntilIdle()

        assertTrue(controller.state.value.useBuiltinImageViewer)
        val first = controller.state.value.visibleEntries.first { it.name == "a_first.jpg" }
        val second = controller.state.value.visibleEntries.first { it.name == "b_second.png" }

        // Default click opens built-in image viewer with ordered folder images
        controller.openFile(second)
        advanceUntilIdle()
        val viewer = controller.state.value.imageViewer!!
        assertEquals(listOf("a_first.jpg", "b_second.png"), viewer.entries.map { it.name })
        assertEquals(1, viewer.currentIndex)

        controller.setImageViewerIndex(0)
        assertEquals("a_first.jpg", controller.state.value.imageViewer?.currentEntry?.name)

        controller.closeImageViewer()
        assertEquals(null, controller.state.value.imageViewer)

        // Opting out routes normal image clicks to external open events
        controller.setUseBuiltinImageViewer(false)
        assertEquals(false, persistedViewerPref)
        controller.openFile(first)
        advanceUntilIdle()
        assertEquals(null, controller.state.value.imageViewer)
        assertTrue(events.filterIsInstance<UiEvent.DownloadAndOpen>().any { it.entry.path == first.path })

        collectJob.cancel()
        controller.dispose()
    }

    @Test
    fun `themeMode and progressDetailTarget state transitions and callbacks work`() = runTest {
        val backend = FakeRcloneBackend()
        val persistedThemes = mutableListOf<com.mobilerclone.ui.theme.AppThemeMode>()
        val controller = MainController(
            backend = backend,
            dispatcher = StandardTestDispatcher(testScheduler),
            initialThemeMode = com.mobilerclone.ui.theme.AppThemeMode.SYSTEM,
            onThemeModeChanged = { persistedThemes += it }
        )
        controller.start()
        advanceUntilIdle()

        assertEquals(com.mobilerclone.ui.theme.AppThemeMode.SYSTEM, controller.state.value.themeMode)
        controller.setThemeMode(com.mobilerclone.ui.theme.AppThemeMode.DARK)
        assertEquals(com.mobilerclone.ui.theme.AppThemeMode.DARK, controller.state.value.themeMode)
        assertEquals(listOf(com.mobilerclone.ui.theme.AppThemeMode.DARK), persistedThemes)

        controller.openProgressDetail(ProgressDetailTarget.MediaCache)
        assertEquals(ProgressDetailTarget.MediaCache, controller.state.value.progressDetailTarget)
        controller.openProgressDetail(ProgressDetailTarget.Batch("batch-1"))
        assertEquals(ProgressDetailTarget.Batch("batch-1"), controller.state.value.progressDetailTarget)
        controller.closeProgressDetail()
        assertNull(controller.state.value.progressDetailTarget)

        controller.dispose()
    }

    @Test
    fun `the choice in the picture viewer counts for the next pictures`() = runTest {
        val backend = FakeRcloneBackend()
        backend.files["local"]!!["img1.jpg"] = ByteArray(100)
        val saved = mutableListOf<MediaCacheConfig>()
        val controller = MainController(
            backend, dispatcher = StandardTestDispatcher(testScheduler), onMediaCacheConfigChanged = { saved += it }
        )
        controller.start()
        advanceUntilIdle()
        val picture = controller.state.value.visibleEntries.first { it.name == "img1.jpg" }
        fun small() = controller.state.value.imageViewer!!.preferCached

        controller.openFile(picture)
        assertFalse(small())
        controller.switchViewerCopies(small = true)
        assertTrue(small())
        controller.closeImageViewer()
        controller.openFile(picture)
        assertTrue(small())
        assertTrue(saved.single().prefersCopy(video = false))
        assertFalse(saved.single().prefersCopy(video = true))

        // One original from the menu leaves the choice alone.
        controller.openImageViewer(picture, forceOriginal = true)
        assertFalse(small())
        controller.openImageViewer(picture)
        assertTrue(small())
        controller.switchViewerCopies(small = false)
        assertFalse(saved.last().prefersCopy(video = false))
        assertEquals(2, saved.size)
        controller.dispose()
    }

    @Test
    fun `the choice in the video player counts for the next videos`() = runTest {
        val fake = FakeRcloneBackend()
        fake.files["local"]!!["Movies/.img/demo.mp4.mp4"] = ByteArray(7)
        val saved = mutableListOf<MediaCacheConfig>()
        val controller = MainController(
            fake, dispatcher = StandardTestDispatcher(testScheduler), onMediaCacheConfigChanged = { saved += it }
        )
        controller.start()
        advanceUntilIdle()
        controller.navigateToPath("Movies")
        advanceUntilIdle()
        val video = controller.state.value.entries.first { it.name == "demo.mp4" }
        @Suppress("UNCHECKED_CAST")
        val state = MainController::class.java.getDeclaredField("_state").apply { isAccessible = true }
            .get(controller) as MutableStateFlow<MainUiState>
        fun player() = controller.state.value.videoPlayer!!
        val copies = MediaCacheManifest(
            entries = mapOf(
                video.name to CachedMediaEntry(
                    video.name, video.size, 0, MediaKind.VIDEO,
                    cachedFileName = "demo.mp4.mp4", cachedMimeType = "video/mp4", cachedSize = 7
                )
            )
        )

        // The copy is finished while the original already plays.
        controller.openFile(video)
        runCurrent()
        val stream = player().stream
        assertNull(player().copy)
        state.update { it.withManifest("Movies", copies) }
        assertEquals("Movies/.img/demo.mp4.mp4", player().copy!!.path)
        assertFalse(player().showCopy)
        assertEquals("it plays on", stream, player().stream)

        controller.switchVideoCopy(small = true, positionMs = 42_000)
        runCurrent()
        assertEquals(42_000, player().startMs)
        assertEquals("Movies/.img/demo.mp4.mp4", player().source.path)
        assertEquals(listOf(player().stream!!.token), fake.activeStreams.toList())
        controller.closeVideoPlayer()
        controller.openFile(video)
        assertTrue(player().showCopy)
        assertTrue(saved.single().prefersCopy(video = true))
        assertFalse(saved.single().prefersCopy(video = false))

        controller.switchVideoCopy(small = false, positionMs = 0)
        controller.closeVideoPlayer()
        controller.openFile(video)
        assertEquals(video, player().source)
        assertFalse(saved.last().prefersCopy(video = true))
        controller.closeVideoPlayer()
        advanceUntilIdle()
        controller.dispose()
    }

    @Test
    fun `settings of older versions open videos like pictures`() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true; encodeDefaults = true }
        val old = json.decodeFromString<MediaCacheConfig>("""{"enabled":true,"preferCachedWhenOpening":true}""").normalized()
        assertTrue(old.prefersCopy(video = true))
        val next = json.decodeFromString<MediaCacheConfig>(json.encodeToString(MediaCacheConfig.serializer(), old.copy(preferCachedWhenOpening = false)))
        assertTrue(next.prefersCopy(video = true))
        assertFalse(next.prefersCopy(video = false))
    }

    @Test
    fun `fast manifest preload populates img thumbnails even when auto cache disabled`() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val workRoot = java.nio.file.Files.createTempDirectory("ctrl_fast_manifest_test").toFile()
        try {
            val fake = FakeRcloneBackend()
            fake.files["cloud"] = linkedMapOf()
            fake.files["cloud"]!!["Gallery"] = null
            fake.files["cloud"]!!["Gallery/pic.jpg"] = ByteArray(2048) { 4 }
            fake.files["cloud"]!!["Gallery/.img"] = null
            val manifestJson = """
                {
                  "schema_version": 1,
                  "updated_at_millis": 1000,
                  "entries": {
                    "pic.jpg": {
                      "source_name": "pic.jpg",
                      "source_size": 2048,
                      "source_mod_time_millis": 0,
                      "media_kind": "IMAGE",
                      "cached_file_name": "pic.jpg.webp",
                      "cached_mime_type": "image/webp",
                      "cached_size": 256
                    }
                  }
                }
            """.trimIndent()
            fake.files["cloud"]!!["Gallery/.img/.manifest.json"] = manifestJson.toByteArray()
            fake.files["cloud"]!!["Gallery/.img/pic.jpg.webp"] = ByteArray(256) { 2 }

            val ioBackend = object : RcloneBackend by fake {
                override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
                    val bytes = fake.files[remote]?.get(path.trim('/')) ?: ByteArray(0)
                    java.io.File(destLocalPath).apply { parentFile?.mkdirs(); writeBytes(bytes) }
                    return bytes.size.toLong()
                }
            }
            val mockCompressor = object : com.mobilerclone.cache.MediaCompressionEngine {
                override suspend fun compressImage(
                    sourceFile: java.io.File,
                    destFile: java.io.File,
                    algorithm: com.mobilerclone.cache.ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ) = error("unused")
                override suspend fun extractVideoPoster(
                    sourceFileOrUrl: String,
                    isHttpUrl: Boolean,
                    destFile: java.io.File,
                    imageAlgorithm: com.mobilerclone.cache.ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ) = null
                override suspend fun compressVideo(
                    sourceFile: java.io.File,
                    destFile: java.io.File,
                    algorithm: com.mobilerclone.cache.VideoCompressionAlgorithm,
                    qualityPercent: Int,
                    maxWidthPx: Int
                ) = error("unused")
            }
            val cacheMgr = com.mobilerclone.cache.FolderMediaCacheManager(
                backend = ioBackend,
                compressor = mockCompressor,
                workRootDir = workRoot,
                ioDispatcher = dispatcher
            )
            val controller = MainController(
                backend = ioBackend,
                dispatcher = dispatcher,
                mediaCacheManager = cacheMgr,
                initialMediaCacheConfig = com.mobilerclone.cache.MediaCacheConfig(enabled = false)
            )
            controller.start()
            advanceUntilIdle()

            controller.openRemote("cloud")
            advanceUntilIdle()
            val galleryDir = controller.state.value.visibleEntries.first { it.name == "Gallery" }
            controller.openFile(galleryDir)
            advanceUntilIdle()

            val manifest = controller.state.value.currentFolderCacheManifest
            assertNotNull(manifest)
            assertTrue(manifest!!.entries.containsKey("pic.jpg"))
            controller.dispose()
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun startWithSessionNavSnapshotRestoresLocationAndSettings() = runTest {
        val fake = FakeRcloneBackend()
        fake.configs["cloud"] = linkedMapOf("type" to "s3", "endpoint" to "https://s3.example.com")
        fake.files["cloud"] = linkedMapOf(
            "Photos" to null,
            "Photos/2026" to null,
            "Photos/2026/b_sunset.jpg" to ByteArray(64) { 1 },
            "Photos/2026/a_sunrise.png" to ByteArray(64) { 2 }
        )
        val dispatcher = StandardTestDispatcher(testScheduler)
        val controller = MainController(backend = fake, dispatcher = dispatcher)

        controller.start(
            SessionNavSnapshot(
                activeTab = AppTab.REMOTES,
                currentRemote = "cloud",
                currentPath = "Photos/2026",
                viewMode = ExplorerViewMode.GRID,
                isGridFullScreen = false,
                sortOrder = SortOrder.NAME_DESC,
                searchQuery = "sun"
            )
        )
        advanceUntilIdle()

        val s = controller.state.value
        assertFalse(s.isInitializing)
        assertEquals(AppTab.REMOTES, s.activeTab)
        assertEquals("cloud", s.currentRemote)
        assertEquals("Photos/2026", s.currentPath)
        assertEquals(ExplorerViewMode.GRID, s.viewMode)
        assertEquals(SortOrder.NAME_DESC, s.sortOrder)
        assertEquals("sun", s.searchQuery)
        assertEquals(listOf("b_sunset.jpg", "a_sunrise.png"), s.visibleEntries.map { it.name })

        // Verify captureNavSnapshot round-trips accurately
        val snap = controller.captureNavSnapshot()
        assertEquals(AppTab.REMOTES, snap.activeTab)
        assertEquals("cloud", snap.currentRemote)
        assertEquals("Photos/2026", snap.currentPath)
        assertEquals(ExplorerViewMode.GRID, snap.viewMode)
        controller.dispose()
    }

    @Test
    fun startWithMissingRestoredFolderFallsBackToRootCleanly() = runTest {
        val fake = FakeRcloneBackend()
        val failingBackend = object : RcloneBackend by fake {
            override suspend fun list(remote: String, path: String): List<FileEntry> {
                if (path == "NoSuchFolder/Nested") throw RcloneException("directory not found")
                return fake.list(remote, path)
            }
        }
        val dispatcher = StandardTestDispatcher(testScheduler)
        val controller = MainController(backend = failingBackend, dispatcher = dispatcher)

        controller.start(
            SessionNavSnapshot(
                activeTab = AppTab.EXPLORER,
                currentRemote = "local",
                currentPath = "NoSuchFolder/Nested",
                viewMode = ExplorerViewMode.LIST
            )
        )
        advanceUntilIdle()

        val s = controller.state.value
        assertFalse(s.isInitializing)
        assertEquals("local", s.currentRemote)
        assertEquals("", s.currentPath)
        assertNull(s.errorMessage)
        assertTrue(s.entries.any { it.name == "Documents" })
        controller.dispose()
    }

    @Test
    fun startWithoutSnapshotStartsFreshAtDefaultLocalExplorer() = runTest {
        val fake = FakeRcloneBackend()
        fake.configs["cloud"] = linkedMapOf("type" to "s3")
        fake.files["cloud"] = linkedMapOf()
        val dispatcher = StandardTestDispatcher(testScheduler)
        val controller = MainController(backend = fake, dispatcher = dispatcher)

        controller.start(restoreState = null)
        advanceUntilIdle()

        val s = controller.state.value
        assertEquals(AppTab.EXPLORER, s.activeTab)
        assertEquals("local", s.currentRemote)
        assertEquals("", s.currentPath)
        assertEquals(ExplorerViewMode.LIST, s.viewMode)
        controller.dispose()
    }

    /** Answers when the test says so. */
    private class SlowBackend(private val base: FakeRcloneBackend) : RcloneBackend by base {
        val gates = mutableMapOf<String, CompletableDeferred<Unit>>()
        val limits = mutableListOf<TransferLimits>()

        override suspend fun list(remote: String, path: String): List<FileEntry> {
            gates[path]?.await()
            return base.list(remote, path)
        }

        override suspend fun writeText(remote: String, path: String, content: String) {
            gates["write"]?.await()
            base.writeText(remote, path, content)
        }

        override suspend fun setTransferLimits(limits: TransferLimits) {
            gates["limits ${limits.uploads}"]?.await()
            this.limits += limits
        }
    }

    @Test
    fun `a slow folder does not pull the user back`() = runTest {
        val backend = SlowBackend(FakeRcloneBackend())
        val controller = MainController(backend, dispatcher = StandardTestDispatcher(testScheduler))
        controller.start()
        advanceUntilIdle()
        val slow = CompletableDeferred<Unit>().also { backend.gates["Documents"] = it }

        controller.navigateToPath("Documents")
        advanceUntilIdle()
        assertTrue(controller.state.value.isLoadingFiles)
        controller.navigateToPath("Movies")
        advanceUntilIdle()
        slow.complete(Unit)
        advanceUntilIdle()

        val s = controller.state.value
        assertEquals("Movies", s.currentPath)
        assertEquals(listOf("demo.mp4"), s.entries.map { it.name })
        assertFalse(s.isLoadingFiles)
        controller.dispose()
    }

    @Test
    fun `a folder that can't be opened does not show the files of the last one`() = runTest {
        val backend = SlowBackend(FakeRcloneBackend())
        val controller = MainController(backend, dispatcher = StandardTestDispatcher(testScheduler))
        controller.start()
        advanceUntilIdle()
        backend.gates["Movies"] = CompletableDeferred<Unit>().apply { completeExceptionally(RcloneException("offline")) }

        controller.navigateToPath("Movies")
        advanceUntilIdle()
        assertEquals("offline", controller.state.value.errorMessage)
        assertTrue(controller.state.value.entries.isEmpty())

        // But a failed refresh keeps what is there.
        controller.navigateToPath("Documents")
        advanceUntilIdle()
        backend.gates["Documents"] = CompletableDeferred<Unit>().apply { completeExceptionally(RcloneException("offline")) }
        controller.refreshCurrentDirectory()
        advanceUntilIdle()
        assertEquals(listOf("welcome.md"), controller.state.value.entries.map { it.name })
        controller.dispose()
    }

    @Test
    fun `files of another remote are gone at once`() = runTest {
        val fake = FakeRcloneBackend()
        fake.configs["cloud"] = linkedMapOf("type" to "s3")
        fake.files["cloud"] = linkedMapOf("a/b.txt" to ByteArray(1))
        val backend = SlowBackend(fake)
        val controller = MainController(backend, dispatcher = StandardTestDispatcher(testScheduler))
        controller.start()
        advanceUntilIdle()
        val slow = CompletableDeferred<Unit>().also { backend.gates["a"] = it }
        controller.openRemote("cloud", "a")
        advanceUntilIdle()
        assertTrue(controller.state.value.entries.isEmpty())
        slow.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("b.txt"), controller.state.value.entries.map { it.name })
        controller.dispose()
    }

    @Test
    fun `removing the open remote opens another one`() = runTest {
        val fake = FakeRcloneBackend()
        fake.configs["cloud"] = linkedMapOf("type" to "s3")
        fake.files["cloud"] = linkedMapOf("a" to null, "a/b.txt" to ByteArray(1))
        val controller = MainController(fake, dispatcher = StandardTestDispatcher(testScheduler))
        controller.start()
        advanceUntilIdle()
        controller.openRemote("cloud", "a")
        advanceUntilIdle()
        controller.deleteRemote("cloud")
        advanceUntilIdle()

        val s = controller.state.value
        assertEquals("local" to "", s.currentRemote to s.currentPath)
        assertTrue(s.entries.any { it.name == "Documents" })
        controller.dispose()
    }

    @Test
    fun `text typed while it is being saved is not lost`() = runTest {
        val backend = SlowBackend(FakeRcloneBackend())
        val controller = MainController(backend, dispatcher = StandardTestDispatcher(testScheduler))
        controller.start()
        advanceUntilIdle()
        controller.createNewTextFile("note.txt")
        controller.updateEditorContent("one")
        val writing = CompletableDeferred<Unit>().also { backend.gates["write"] = it }
        controller.saveEditorDocument(closeAfterSave = true)
        advanceUntilIdle()
        controller.updateEditorContent("one two")
        writing.complete(Unit)
        advanceUntilIdle()

        val doc = controller.state.value.editorDoc
        assertEquals("one two", doc?.content)
        assertTrue(doc!!.isDirty)
        controller.saveEditorDocument(closeAfterSave = true)
        advanceUntilIdle()
        assertNull(controller.state.value.editorDoc)
        assertEquals("one two", backend.readText("local", "note.txt"))
        controller.dispose()
    }

    @Test
    fun `the engine ends up with the last transfer limits`() = runTest {
        val backend = SlowBackend(FakeRcloneBackend())
        val saved = mutableListOf<TransferLimits>()
        val controller = MainController(
            backend, dispatcher = StandardTestDispatcher(testScheduler), onTransferLimitsChanged = { saved += it }
        )
        val first = CompletableDeferred<Unit>().also { backend.gates["limits 5"] = it }
        controller.setTransferLimits(TransferLimits(5, 5))
        advanceUntilIdle()
        controller.setTransferLimits(TransferLimits(6, 6))
        controller.setTransferLimits(TransferLimits(7, 5000))
        advanceUntilIdle()
        first.complete(Unit)
        advanceUntilIdle()
        assertEquals(TransferLimits(7, TransferLimits.MAX), backend.limits.last())
        assertEquals(TransferLimits(7, TransferLimits.MAX), saved.last())
        controller.dispose()
    }
}
