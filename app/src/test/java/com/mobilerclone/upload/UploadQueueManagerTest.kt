package com.mobilerclone.upload

import com.mobilerclone.JobHold
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneException
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.ui.FakeRcloneBackend
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

class UploadQueueManagerTest {

    private class TestUploadBackend(
        private val delegate: FakeRcloneBackend = FakeRcloneBackend()
    ) : RcloneBackend by delegate {
        val uploadCounts = ConcurrentHashMap<String, AtomicInteger>()
        val createdDirs = mutableListOf<String>()
        val failOnRemotePath = ConcurrentHashMap<String, String>()
        val hiddenFlags = mutableListOf<Boolean>()
        val activeJobs = ConcurrentHashMap<String, TransferJob>()

        override suspend fun mkdir(remote: String, path: String) {
            createdDirs += "$remote:${path.trim('/')}"
            delegate.mkdir(remote, path)
        }

        override suspend fun uploadLocalTrackedWithId(
            localPath: String,
            remote: String,
            path: String,
            transferId: String,
            hiddenFromList: Boolean
        ) {
            hiddenFlags += hiddenFromList
            val key = "$remote:${path.trim('/')}"
            val size = File(localPath).length()
            if (transferId.isNotBlank()) {
                activeJobs[transferId] = TransferJob(
                    id = transferId,
                    operation = "upload",
                    srcRemote = "local",
                    srcPath = File(localPath).name,
                    dstRemote = remote,
                    dstPath = path,
                    status = "running",
                    totalBytes = size,
                    transferredBytes = size / 2,
                    speedBytesPerSec = 1024.0
                )
            }
            val injectedErr = failOnRemotePath[key]
            if (injectedErr != null) {
                throw IllegalStateException(injectedErr)
            }
            delegate.uploadLocal(localPath, remote, path)
            uploadCounts.computeIfAbsent(key) { AtomicInteger(0) }.incrementAndGet()
            if (transferId.isNotBlank()) {
                activeJobs[transferId] = activeJobs[transferId]!!.copy(
                    status = "completed",
                    transferredBytes = size
                )
            }
        }

        override suspend fun getTransfer(id: String): TransferJob {
            return activeJobs[id] ?: delegate.getTransfer(id)
        }
    }

    private class FakeUploadSourceBridge(
        private val tree: UploadSourceBridge.DiscoveredTree,
        private val payloads: Map<String, ByteArray>
    ) : UploadSourceBridge {
        var revokeSafReadsAfterDiscover = false
        var safReadsRevoked = false

        override fun discoverSafTree(treeUriString: String): UploadSourceBridge.DiscoveredTree {
            if (revokeSafReadsAfterDiscover) {
                safReadsRevoked = true
            }
            return tree
        }

        override fun discoverSafFiles(uriStrings: List<String>): List<UploadSourceBridge.DiscoveredFile> {
            return tree.files
        }

        override fun copyUriToFile(uriString: String, destFile: File): Long {
            // Note: copyUriToFile runs during upfront staging BEFORE caller may simulate late revocation.
            if (!safReadsRevoked || destFile.parentFile?.name?.startsWith("up-") == true && destFile.exists()) {
                // normal
            }
            val data = payloads[uriString] ?: error("Missing mock payload for $uriString")
            destFile.parentFile?.mkdirs()
            destFile.writeBytes(data)
            return data.size.toLong()
        }

        override fun localStorageFile(relPath: String): File? = null
    }

    private suspend fun waitUntil(timeoutMs: Long = 5000L, predicate: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (!predicate()) {
            if (System.currentTimeMillis() >= deadline) {
                throw AssertionError("Timed out waiting for condition")
            }
            delay(25)
        }
    }

    @Test
    fun upfrontStagingSurvivesLateSafRevocationAndTracksSingleBatchCount() = runBlocking {
        val workDir = Files.createTempDirectory("upload_queue_stage_test").toFile()
        try {
            val backend = TestUploadBackend()
            val files = listOf(
                UploadSourceBridge.DiscoveredFile("a.jpg", "a.jpg", 12, "content://saf/1"),
                UploadSourceBridge.DiscoveredFile("b.jpg", "sub/b.jpg", 16, "content://saf/2"),
                UploadSourceBridge.DiscoveredFile("c.jpg", "sub/nested/c.jpg", 20, "content://saf/3")
            )
            val payloads = mapOf(
                "content://saf/1" to ByteArray(12) { 1 },
                "content://saf/2" to ByteArray(16) { 2 },
                "content://saf/3" to ByteArray(20) { 3 }
            )
            var safReadsAllowed = true
            val bridge = object : UploadSourceBridge {
                override fun discoverSafTree(treeUriString: String) = UploadSourceBridge.DiscoveredTree(
                    rootName = "Vacation",
                    dirs = listOf("sub", "sub/nested"),
                    files = files
                )

                override fun discoverSafFiles(uriStrings: List<String>) = files
                override fun copyUriToFile(uriString: String, destFile: File): Long {
                    if (!safReadsAllowed) throw SecurityException("Permission revocation simulated after staging")
                    val bytes = payloads.getValue(uriString)
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(bytes)
                    return bytes.size.toLong()
                }

                override fun localStorageFile(relPath: String): File? = null
            }

            val fgCalls = AtomicInteger(0)
            val manager = UploadQueueManager(
                backend = backend,
                sourceBridge = bridge,
                storageRootDir = workDir,
                onNeedForegroundService = { fgCalls.incrementAndGet() },
                dispatcher = Dispatchers.IO,
                minStagingHeadroomBytes = 0L,
                retryDelaysMs = listOf(10L)
            )
            // Delay engine readiness briefly so preparation & staging complete before upload begins;
            // then revoke SAF reads before engine becomes ready!
            val batchId = manager.enqueueSafFolder("content://tree/vacation", "drive", "Backups")
            waitUntil {
                val b = manager.batches.value.firstOrNull { it.id == batchId }
                b != null && b.manifestPrepared && b.stagedFiles == 3
            }
            safReadsAllowed = false
            manager.onEngineReady()

            waitUntil {
                manager.batches.value.firstOrNull { it.id == batchId }?.status == UploadBatchStatus.COMPLETED
            }

            val done = manager.batches.value.first { it.id == batchId }
            assertEquals(3, done.totalFiles)
            assertEquals(3, done.completedFiles)
            assertEquals(0, done.failedFiles)
            assertEquals(48L, done.completedBytes)
            assertTrue(backend.hiddenFlags.isNotEmpty() && backend.hiddenFlags.all { it })
            assertTrue(backend.listTransfers().isEmpty())
            assertTrue(backend.createdDirs.contains("drive:Backups/Vacation/sub/nested"))
            assertFalse(File(workDir, "upload_staging/$batchId").exists())
            assertTrue(fgCalls.get() >= 1)
            manager.shutdown()
        } finally {
            workDir.deleteRecursively()
        }
    }

    @Test
    fun interruptedUploadResumesFromWhereItLeftOffWithoutReuploadingCompletedFiles() = runBlocking {
        val workDir = Files.createTempDirectory("upload_queue_resume_test").toFile()
        try {
            val backend = TestUploadBackend()
            backend.failOnRemotePath["drive:Trip/p2.jpg"] = "connection reset by peer"

            val files = listOf(
                UploadSourceBridge.DiscoveredFile("p1.jpg", "p1.jpg", 10, "content://saf/1"),
                UploadSourceBridge.DiscoveredFile("p2.jpg", "p2.jpg", 20, "content://saf/2"),
                UploadSourceBridge.DiscoveredFile("p3.jpg", "p3.jpg", 30, "content://saf/3")
            )
            val payloads = mapOf(
                "content://saf/1" to ByteArray(10) { 1 },
                "content://saf/2" to ByteArray(20) { 2 },
                "content://saf/3" to ByteArray(30) { 3 }
            )
            val bridge = object : UploadSourceBridge {
                override fun discoverSafTree(treeUriString: String) = UploadSourceBridge.DiscoveredTree(
                    rootName = "Trip",
                    dirs = emptyList(),
                    files = files
                )

                override fun discoverSafFiles(uriStrings: List<String>) = files
                override fun copyUriToFile(uriString: String, destFile: File): Long {
                    val bytes = payloads.getValue(uriString)
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(bytes)
                    return bytes.size.toLong()
                }

                override fun localStorageFile(relPath: String): File? = null
            }

            val manager = UploadQueueManager(
                backend = backend,
                sourceBridge = bridge,
                storageRootDir = workDir,
                dispatcher = Dispatchers.IO,
                minStagingHeadroomBytes = 0L,
                retryDelaysMs = listOf(10L)
            )
            manager.setTransferLimits(TransferLimits(uploads = 1))
            manager.onEngineReady()
            val batchId = manager.enqueueSafFolder("content://tree/trip", "drive", "")

            waitUntil {
                val b = manager.batches.value.firstOrNull { it.id == batchId }
                b != null && b.status == UploadBatchStatus.INTERRUPTED
            }

            val interrupted = manager.batches.value.first { it.id == batchId }
            assertEquals(1, interrupted.completedFiles)
            assertEquals(3, interrupted.totalFiles)
            assertTrue(interrupted.canResume)
            assertTrue(interrupted.lastError.contains("connection reset"))

            // Recover network and resume
            backend.failOnRemotePath.remove("drive:Trip/p2.jpg")
            manager.resumeBatch(batchId)

            waitUntil {
                manager.batches.value.firstOrNull { it.id == batchId }?.status == UploadBatchStatus.COMPLETED
            }

            val completed = manager.batches.value.first { it.id == batchId }
            assertEquals(3, completed.completedFiles)
            assertEquals(1, backend.uploadCounts["drive:Trip/p1.jpg"]?.get())
            assertEquals(1, backend.uploadCounts["drive:Trip/p2.jpg"]?.get())
            assertEquals(1, backend.uploadCounts["drive:Trip/p3.jpg"]?.get())
            manager.shutdown()
        } finally {
            workDir.deleteRecursively()
        }
    }

    @Test
    fun processRestartAutomaticallyResumesIncompleteRunningBatch() = runBlocking {
        val workDir = Files.createTempDirectory("upload_queue_restart_test").toFile()
        try {
            val backend1 = TestUploadBackend()
            val secondFileStarted = AtomicBoolean(false)
            val gateBackend = object : RcloneBackend by backend1 {
                override suspend fun uploadLocalTrackedWithId(
                    localPath: String,
                    remote: String,
                    path: String,
                    transferId: String,
                    hiddenFromList: Boolean
                ) {
                    if (path.endsWith("2.jpg")) {
                        secondFileStarted.set(true)
                        delay(60_000)
                    }
                    backend1.uploadLocalTrackedWithId(localPath, remote, path, transferId, hiddenFromList)
                }
            }
            val files = listOf(
                UploadSourceBridge.DiscoveredFile("1.jpg", "1.jpg", 8, "content://saf/1"),
                UploadSourceBridge.DiscoveredFile("2.jpg", "2.jpg", 8, "content://saf/2"),
                UploadSourceBridge.DiscoveredFile("3.jpg", "3.jpg", 8, "content://saf/3")
            )
            val bridge = object : UploadSourceBridge {
                override fun discoverSafTree(treeUriString: String) =
                    UploadSourceBridge.DiscoveredTree("Album", emptyList(), files)

                override fun discoverSafFiles(uriStrings: List<String>) = files
                override fun copyUriToFile(uriString: String, destFile: File): Long {
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(ByteArray(8) { 9 })
                    return 8L
                }

                override fun localStorageFile(relPath: String): File? = null
            }

            val mgr1 = UploadQueueManager(
                backend = gateBackend,
                sourceBridge = bridge,
                storageRootDir = workDir,
                dispatcher = Dispatchers.IO,
                minStagingHeadroomBytes = 0L,
                retryDelaysMs = listOf(10L)
            )
            mgr1.setTransferLimits(TransferLimits(uploads = 1))
            mgr1.onEngineReady()
            val batchId = mgr1.enqueueSafFolder("content://tree/album", "drive", "")
            waitUntil { secondFileStarted.get() }
            // Simulate abrupt app kill while uploading item #2 (item #1 already persisted as COMPLETED)
            mgr1.shutdown()

            // Fresh UploadQueueManager on next app launch shares backend storage & disk state
            val mgr2 = UploadQueueManager(
                backend = backend1,
                sourceBridge = bridge,
                storageRootDir = workDir,
                dispatcher = Dispatchers.IO,
                minStagingHeadroomBytes = 0L,
                retryDelaysMs = listOf(10L)
            )
            mgr2.onEngineReady()
            waitUntil {
                mgr2.batches.value.firstOrNull { it.id == batchId }?.status == UploadBatchStatus.COMPLETED
            }

            val done = mgr2.batches.value.first { it.id == batchId }
            assertEquals(3, done.completedFiles)
            assertEquals(1, backend1.uploadCounts["drive:Album/1.jpg"]?.get())
            assertEquals(1, backend1.uploadCounts["drive:Album/2.jpg"]?.get())
            assertEquals(1, backend1.uploadCounts["drive:Album/3.jpg"]?.get())
            mgr2.shutdown()
        } finally {
            workDir.deleteRecursively()
        }
    }

    @Test
    fun bulkFolderDownloadDiscoverRecursivelyAndResumesAfterInterruption() = runBlocking {
        val workDir = Files.createTempDirectory("download_queue_work").toFile()
        val destDir = Files.createTempDirectory("download_queue_dest").toFile()
        try {
            val delegate = FakeRcloneBackend()
            delegate.files["drive"] = linkedMapOf(
                "Trips" to null,
                "Trips/Day1" to null,
                "Trips/Day1/photo1.jpg" to ByteArray(64) { 1 },
                "Trips/Day1/.img" to null,
                "Trips/Day1/.img/photo1.jpg.webp" to ByteArray(16) { 2 },
                "Trips/notes.txt" to "hello world".toByteArray(),
                "summary.md" to "summary".toByteArray()
            )
            val failPaths = ConcurrentHashMap<String, String>()
            failPaths["drive:Trips/notes.txt"] = "connection reset by peer"
            val downloadCounts = ConcurrentHashMap<String, AtomicInteger>()

            val backend = object : RcloneBackend by delegate {
                override suspend fun downloadLocalTrackedWithId(
                    remote: String,
                    path: String,
                    destLocalPath: String,
                    transferId: String,
                    hiddenFromList: Boolean
                ): Long {
                    val key = "$remote:${path.trim('/')}"
                    val injected = failPaths[key]
                    if (injected != null) {
                        throw IllegalStateException(injected)
                    }
                    val bytes = delegate.files[remote]?.get(path.trim('/'))
                        ?: error("Missing remote file $key")
                    File(destLocalPath).apply {
                        parentFile?.mkdirs()
                        writeBytes(bytes)
                    }
                    downloadCounts.computeIfAbsent(key) { AtomicInteger(0) }.incrementAndGet()
                    return bytes.size.toLong()
                }
            }

            val bridge = object : UploadSourceBridge {
                override fun discoverSafTree(treeUriString: String) =
                    UploadSourceBridge.DiscoveredTree("", emptyList(), emptyList())
                override fun discoverSafFiles(uriStrings: List<String>) = emptyList<UploadSourceBridge.DiscoveredFile>()
                override fun copyUriToFile(uriString: String, destFile: File) = 0L
                override fun localStorageFile(relPath: String): File? = null
            }

            val manager = UploadQueueManager(
                backend = backend,
                sourceBridge = bridge,
                storageRootDir = workDir,
                dispatcher = Dispatchers.IO,
                minStagingHeadroomBytes = 0L,
                retryDelaysMs = listOf(10L)
            )
            manager.onEngineReady()

            val entries = listOf(
                com.mobilerclone.rclone.FileEntry("Trips", "Trips", 0, "inode/directory", 0, true),
                com.mobilerclone.rclone.FileEntry("summary.md", "summary.md", 7, "text/markdown", 0, false)
            )
            val batchId = manager.enqueueRemoteDownload(
                srcRemote = "drive",
                srcDir = "",
                entries = entries,
                destLocalDirPath = destDir.absolutePath,
                destTreeUri = ""
            )

            waitUntil {
                manager.batches.value.firstOrNull { it.id == batchId }?.status == UploadBatchStatus.INTERRUPTED
            }
            val interrupted = manager.batches.value.first { it.id == batchId }
            assertEquals(TransferBatchDirection.DOWNLOAD, interrupted.direction)
            assertEquals(3, interrupted.totalFiles) // .img entries must be excluded
            assertEquals(1, interrupted.failedFiles)

            // Recover and resume from checkpoint
            failPaths.remove("drive:Trips/notes.txt")
            manager.resumeBatch(batchId)

            waitUntil {
                manager.batches.value.firstOrNull { it.id == batchId }?.status == UploadBatchStatus.COMPLETED
            }
            val completed = manager.batches.value.first { it.id == batchId }
            assertEquals(3, completed.completedFiles)
            assertTrue(File(destDir, "Trips/Day1/photo1.jpg").exists())
            assertTrue(File(destDir, "Trips/notes.txt").readText() == "hello world")
            assertTrue(File(destDir, "summary.md").readText() == "summary")
            assertFalse(File(destDir, "Trips/Day1/.img/photo1.jpg.webp").exists())
            assertEquals(1, downloadCounts["drive:Trips/Day1/photo1.jpg"]?.get())
            assertEquals(1, downloadCounts["drive:summary.md"]?.get())
            manager.shutdown()
        } finally {
            workDir.deleteRecursively()
            destDir.deleteRecursively()
        }
    }

    @Test
    fun updateSkipsFilesThatAreTheSameOnTheRemoteAndKeepsDates() = runBlocking {
        val root = Files.createTempDirectory("upload_update_test").toFile()
        try {
            val fake = FakeRcloneBackend()
            val fakeDate = 1_700_000_000_000L // the date every file has in FakeRcloneBackend
            fake.files["cloud"] = linkedMapOf(
                "Notes" to null,
                "Notes/same.txt" to "same".toByteArray(),
                "Notes/touched.txt" to "touched".toByteArray(),
                "Notes/changed.txt" to "old!".toByteArray(),
                "Notes/only-remote.txt" to "keep me".toByteArray()
            )
            val compared = ConcurrentHashMap<String, Long>()
            val backend = object : RcloneBackend by fake {
                override suspend fun uploadLocalIfDifferentWithId(
                    localPath: String, remote: String, path: String, transferId: String, hiddenFromList: Boolean
                ): Boolean {
                    val file = File(localPath)
                    compared[path] = file.lastModified()
                    if (fake.files["cloud"]!![path]?.contentEquals(file.readBytes()) == true) return false
                    fake.files["cloud"]!![path] = file.readBytes()
                    return true
                }
            }
            val payloads = mapOf(
                "same.txt" to "same", "touched.txt" to "touched", "changed.txt" to "new!", "new.txt" to "new file"
            )
            val staged = mutableListOf<String>()
            val bridge = object : UploadSourceBridge {
                override fun discoverSafTree(treeUriString: String) = UploadSourceBridge.DiscoveredTree(
                    "Notes", emptyList(),
                    payloads.map { (name, text) ->
                        val date = if (name == "same.txt") fakeDate + 400 else fakeDate + 60_000
                        UploadSourceBridge.DiscoveredFile(name, name, text.length.toLong(), name, lastModifiedMillis = date)
                    }
                )
                override fun discoverSafFiles(uriStrings: List<String>) = emptyList<UploadSourceBridge.DiscoveredFile>()
                override fun copyUriToFile(uriString: String, destFile: File): Long {
                    staged += uriString
                    destFile.writeText(payloads.getValue(uriString))
                    return destFile.length()
                }
                override fun localStorageFile(relPath: String): File? = null
            }
            val manager = UploadQueueManager(backend, bridge, root, dispatcher = Dispatchers.IO, minStagingHeadroomBytes = 0L)
            manager.onEngineReady()
            val id = manager.enqueueSafFolder("content://tree", "cloud", "", onlyChanged = true)
            waitUntil { manager.batches.value.any { it.id == id && it.status == UploadBatchStatus.COMPLETED } }

            val done = manager.batches.value.single { it.id == id }
            assertEquals(4, done.completedFiles)
            assertEquals(2, done.unchangedFiles)
            assertEquals("2 files uploaded, 2 already up to date", done.updateSummary)
            assertFalse("the same size and date is enough", "same.txt" in staged)
            assertEquals(setOf("Notes/touched.txt", "Notes/changed.txt", "Notes/new.txt"), compared.keys.toSet())
            assertTrue("the picked file's date is passed on", compared.values.all { it == fakeDate + 60_000 })
            val remote = fake.files["cloud"]!!
            assertEquals("new!", String(remote["Notes/changed.txt"]!!))
            assertEquals("new file", String(remote["Notes/new.txt"]!!))
            assertEquals("keep me", String(remote["Notes/only-remote.txt"]!!))
            manager.shutdown()
        } finally {
            root.deleteRecursively()
        }
    }

    /** Every transfer waits until [finish] or a cancel, and [transfers] shows which ones run. */
    private class GatedBackend : RcloneBackend by FakeRcloneBackend() {
        class Transfer(val path: String, val size: Long) {
            val end = CompletableDeferred<Unit>()
        }

        val transfers = ConcurrentHashMap<String, Transfer>()
        val done = CopyOnWriteArrayList<String>()
        val most = AtomicInteger()

        private suspend fun run(id: String, path: String, size: Long) {
            assertTrue("two at once for $path", transfers.values.none { it.path == path })
            val transfer = Transfer(path, size)
            transfers[id] = transfer
            most.updateAndGet { maxOf(it, transfers.size) }
            try {
                transfer.end.await()
                done += path
            } finally {
                transfers.remove(id)
            }
        }

        fun finish(path: String) = transfers.values.first { it.path == path }.end.complete(Unit)

        fun fail(path: String, message: String) =
            transfers.values.first { it.path == path }.end.completeExceptionally(RcloneException(message))

        val running get() = transfers.values.map { it.path.substringAfterLast('/') }.sorted()

        override suspend fun uploadLocalTrackedWithId(
            localPath: String, remote: String, path: String, transferId: String, hiddenFromList: Boolean
        ) {
            if (!File(localPath).exists()) throw RcloneException("no such file: $localPath")
            run(transferId, path, File(localPath).length())
        }

        override suspend fun downloadLocalTrackedWithId(
            remote: String, path: String, destLocalPath: String, transferId: String, hiddenFromList: Boolean
        ): Long {
            run(transferId, path, 100)
            File(destLocalPath).writeText(path)
            return 100
        }

        override suspend fun getTransfer(id: String): TransferJob {
            val transfer = transfers[id] ?: throw RcloneException("not found")
            return TransferJob(
                id = id, operation = "upload", srcRemote = "", srcPath = "", dstRemote = "", dstPath = transfer.path,
                status = "running", totalBytes = transfer.size, transferredBytes = transfer.size / 2, speedBytesPerSec = 10.0
            )
        }

        override suspend fun cancelTransfer(id: String): Boolean =
            transfers[id]?.end?.completeExceptionally(RcloneException("context canceled")) ?: false
    }

    private class QueueRig(files: Int, val root: File, private val headroom: Long = 0L) {
        val backend = GatedBackend()
        val names = List(files) { "%02d.jpg".format(it) }
        val stagedNow get() = File(root, "upload_staging").walk().filter { it.isFile }.count()
        val bridge = object : UploadSourceBridge {
            override fun discoverSafTree(treeUriString: String) = UploadSourceBridge.DiscoveredTree(
                "Trip", emptyList(), names.map { UploadSourceBridge.DiscoveredFile(it, it, 100, it) }
            )
            override fun discoverSafFiles(uriStrings: List<String>) = emptyList<UploadSourceBridge.DiscoveredFile>()
            override fun copyUriToFile(uriString: String, destFile: File): Long {
                destFile.parentFile?.mkdirs()
                destFile.writeBytes(ByteArray(100))
                return 100
            }
            override fun localStorageFile(relPath: String): File? = null
        }
        val hold = MutableStateFlow<JobHold?>(null)
        var manager = newManager()
        lateinit var id: String
        val batch get() = manager.batches.value.first { it.id == id }

        fun newManager() = UploadQueueManager(
            backend, bridge, root, dispatcher = Dispatchers.IO, minStagingHeadroomBytes = headroom,
            retryDelaysMs = listOf(10L), hold = hold
        )

        suspend fun upload(limit: Int) {
            manager.setTransferLimits(TransferLimits(uploads = limit, downloads = 1))
            manager.onEngineReady()
            id = manager.enqueueSafFolder("content://tree", "drive", "")
        }

        suspend fun finishAll() {
            while (batch.status != UploadBatchStatus.COMPLETED) {
                backend.transfers.values.forEach { it.end.complete(Unit) }
                delay(5)
            }
        }
    }

    private fun withQueue(files: Int, headroom: Long = 0L, test: suspend QueueRig.() -> Unit) = runBlocking {
        val root = Files.createTempDirectory("queue_rig").toFile()
        val rig = QueueRig(files, root, headroom)
        try {
            withTimeout(20_000) { rig.test() }
        } finally {
            rig.manager.shutdown()
            root.deleteRecursively()
        }
    }

    @Test
    fun severalFilesAreUploadedAtOnceAndTheLimitAppliesRightAway() = withQueue(12) {
        upload(limit = 3)
        waitUntil { backend.running.size == 3 }
        waitUntil { batch.activeFileTransferredBytes == 150L }
        assertEquals("00.jpg and 2 more", batch.activeFileName)
        assertEquals(300L, batch.activeFileTotalBytes)
        assertEquals(30.0, batch.speedBytesPerSec, 0.01)
        assertEquals("Uploading 0/12: 00.jpg and 2 more", batch.statusDetail)
        assertEquals(150L, batch.aggregateTransferredBytes)

        // A free place is used at once, without waiting for the others.
        backend.finish("Trip/01.jpg")
        waitUntil { backend.running == listOf("00.jpg", "02.jpg", "03.jpg") }
        assertEquals(1, batch.completedFiles)

        manager.setTransferLimits(TransferLimits(uploads = 5))
        waitUntil { backend.running.size == 5 }
        manager.setTransferLimits(TransferLimits(uploads = 1))
        for (name in listOf("00", "02", "03", "04")) backend.finish("Trip/$name.jpg")
        waitUntil { batch.completedFiles == 5 }
        delay(100)
        assertEquals(listOf("05.jpg"), backend.running)
        finishAll()
        assertEquals(5, backend.most.get())
        assertEquals(names.map { "Trip/$it" }, backend.done.sorted())
        assertEquals("", batch.activeFileName)
    }

    @Test
    fun downloadsHaveTheirOwnLimit() = withQueue(0) {
        manager.setTransferLimits(TransferLimits(uploads = 1, downloads = 6))
        manager.onEngineReady()
        val dest = File(root, "dest")
        val entries = List(8) { FileEntry("$it.jpg", "$it.jpg", 100) } + FileEntry("7.jpg", "other/7.jpg", 100)
        id = manager.enqueueRemoteDownload("drive", "", entries, dest.absolutePath)
        waitUntil { backend.running.size == 6 }
        (0..5).forEach { backend.finish("$it.jpg") }
        waitUntil { backend.running == listOf("6.jpg", "7.jpg", "7.jpg") }
        finishAll()
        // Two files called 7.jpg do not overwrite each other.
        assertEquals((0..7).map { "$it.jpg" }.plus("7 (1).jpg").sorted(), dest.list()!!.sorted())
    }

    @Test
    fun downloadsGetNamesThatThePhoneCanStore() = withQueue(0) {
        manager.onEngineReady()
        val dest = File(root, "dest")
        val entries = listOf("a:b.jpg", "a?b.jpg", "plain.jpg").map { FileEntry(it, "x/$it", 100) }
        id = manager.enqueueRemoteDownload("drive", "x", entries, dest.absolutePath)
        waitUntil { backend.running.size == 3 }
        assertEquals(entries.map { it.name }.sorted(), backend.running)
        finishAll()
        assertEquals(listOf("a_b (1).jpg", "a_b.jpg", "plain.jpg"), dest.list()!!.sorted())
    }

    @Test
    fun pauseStopsAllFilesAndResumeKeepsWhatIsDone() = withQueue(8) {
        upload(limit = 4)
        waitUntil { backend.running.size == 4 }
        backend.finish("Trip/02.jpg")
        waitUntil { "04.jpg" in backend.running }
        manager.pauseBatch(id)
        waitUntil { backend.transfers.isEmpty() && batch.status == UploadBatchStatus.PAUSED }
        delay(100)
        assertTrue(backend.running.isEmpty())
        waitUntil { batch.items.none { it.status == UploadItemStatus.UPLOADING } }
        assertEquals(1, batch.completedFiles)
        assertEquals("", batch.activeFileName)

        // Also when the user changes their mind quickly.
        manager.resumeBatch(id)
        waitUntil { backend.running.size == 4 }
        manager.pauseBatch(id)
        waitUntil { batch.status == UploadBatchStatus.PAUSED }
        manager.resumeBatch(id)
        waitUntil { backend.running.size == 4 }
        finishAll()
        assertEquals("nothing is sent twice", names.map { "Trip/$it" }, backend.done.sorted())
    }

    @Test
    fun aHoldStopsAllFilesAndTheyGoOnByThemselves() = withQueue(8) {
        upload(limit = 4)
        waitUntil { backend.running.size == 4 }
        backend.finish("Trip/02.jpg")
        waitUntil { "04.jpg" in backend.running }
        for (reason in JobHold.entries) {
            hold.value = reason
            waitUntil { backend.transfers.isEmpty() && batch.status == UploadBatchStatus.QUEUED }
            delay(100)
            assertTrue(backend.running.isEmpty())
            assertEquals(1, batch.completedFiles)
            assertEquals("Waiting (1/8 files uploaded)", batch.statusDetail)
            hold.value = null
            waitUntil { backend.running.size == 4 }
        }

        // One that the user paused stays paused.
        hold.value = JobHold.SUSPENDED
        waitUntil { batch.status == UploadBatchStatus.QUEUED }
        manager.pauseBatch(id)
        waitUntil { batch.status == UploadBatchStatus.PAUSED }
        hold.value = null
        delay(100)
        assertTrue(backend.running.isEmpty() && batch.status == UploadBatchStatus.PAUSED)
        manager.resumeBatch(id)
        waitUntil { backend.running.size == 4 }

        // Quick changes do no harm.
        repeat(20) {
            hold.value = JobHold.SUSPENDED
            delay(it.toLong())
            hold.value = null
            delay(it.toLong())
        }
        finishAll()
        assertEquals("nothing is sent twice", names.map { "Trip/$it" }, backend.done.sorted())
    }

    @Test
    fun whatNeedsNoNetworkGoesOnWithMobileData() = withQueue(2) {
        hold.value = JobHold.MOBILE_DATA
        manager.setTransferLimits(TransferLimits(uploads = 2, downloads = 2))
        manager.onEngineReady()
        val online = manager.enqueueSafFolder("content://tree", "drive", "")
        waitUntil { manager.batches.value.any { it.id == online && it.status == UploadBatchStatus.QUEUED } }
        id = manager.enqueueSafFolder("content://tree", "local", "here")
        waitUntil { backend.running.size == 2 }
        finishAll()
        assertEquals(listOf("here/Trip/00.jpg", "here/Trip/01.jpg"), backend.done.sorted())
        id = online
        assertEquals(UploadBatchStatus.QUEUED, batch.status)
        hold.value = null
        finishAll()
    }

    @Test
    fun aLostConnectionStopsTheOtherFilesTooAndTheBatchCanGoOn() = withQueue(6) {
        upload(limit = 3)
        waitUntil { backend.running.size == 3 }
        backend.finish("Trip/00.jpg")
        waitUntil { "03.jpg" in backend.running }
        // The second attempt still finds the staged file.
        backend.fail("Trip/01.jpg", "connection reset")
        waitUntil { batch.items[1].attempts == 2 && "01.jpg" in backend.running }
        backend.fail("Trip/01.jpg", "connection reset")
        waitUntil { batch.status == UploadBatchStatus.INTERRUPTED }
        assertTrue(backend.running.isEmpty())
        assertEquals("connection reset", batch.lastError)
        assertEquals(1, batch.completedFiles)
        assertEquals(1, batch.failedFiles)

        // After a restart of the app, only the rest is sent.
        manager.shutdown()
        manager = newManager()
        manager.onEngineReady()
        manager.resumeBatch(id)
        finishAll()
        assertEquals(names.map { "Trip/$it" }, backend.done.sorted())
        assertEquals(0, stagedNow)
    }

    @Test
    fun cancelStopsAllFilesAndRemovesTheCopies() = withQueue(5) {
        upload(limit = 3)
        waitUntil { backend.running.size == 3 }
        manager.cancelBatch(id)
        waitUntil { batch.status == UploadBatchStatus.CANCELLED && backend.transfers.isEmpty() }
        waitUntil { stagedNow == 0 }
        delay(100)
        assertTrue(backend.running.isEmpty())
        assertTrue(backend.done.isEmpty())
    }

    @Test
    fun withLittleSpaceFilesAreCopiedOneAtATime() = withQueue(5, headroom = Long.MAX_VALUE / 4) {
        upload(limit = 4)
        waitUntil { backend.running.size == 1 }
        delay(300)
        assertEquals(1, stagedNow)
        finishAll()
        assertEquals(1, backend.most.get())
        assertEquals(5, backend.done.size)
    }
}
