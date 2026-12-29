package com.mobilerclone.upload

import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.ui.FakeRcloneBackend
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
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
}
