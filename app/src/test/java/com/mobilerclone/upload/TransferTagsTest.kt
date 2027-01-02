package com.mobilerclone.upload

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.ui.FakeRcloneBackend
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** Tags are added to those at the other end. Their file is never replaced like others. */
class TransferTagsTest {
    private val base = FakeRcloneBackend()
    private val backend = object : RcloneBackend by base {
        override suspend fun uploadLocalTrackedWithId(localPath: String, remote: String, path: String, transferId: String, hiddenFromList: Boolean) {
            base.files.getOrPut(remote) { linkedMapOf() }[path] = File(localPath).readBytes()
        }

        override suspend fun downloadLocalTrackedWithId(remote: String, path: String, destLocalPath: String, transferId: String, hiddenFromList: Boolean) =
            downloadLocal(remote, path, destLocalPath)

        override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
            File(destLocalPath).parentFile?.mkdirs()
            File(destLocalPath).writeBytes(base.files.getValue(remote)[path]!!)
            return 1
        }
    }

    /** A folder that was picked with the system, as the files in it. */
    private val picked = linkedMapOf<String, ByteArray>()
    private val bridge = object : UploadSourceBridge {
        override fun discoverSafTree(treeUriString: String) = UploadSourceBridge.DiscoveredTree(
            "Trip", emptyList(),
            picked.map { (name, data) -> UploadSourceBridge.DiscoveredFile(name, name, data.size.toLong(), contentUri = name) }
        )

        override fun discoverSafFiles(uriStrings: List<String>) = emptyList<UploadSourceBridge.DiscoveredFile>()
        override fun copyUriToFile(uriString: String, destFile: File): Long {
            destFile.parentFile?.mkdirs()
            destFile.writeBytes(picked.getValue(uriString))
            return 1
        }

        override fun copyFileToSafTree(localFile: File, treeUriString: String, relativePath: String): Long {
            picked[relativePath] = localFile.readBytes()
            return 1
        }

        override fun readFromSafTree(treeUriString: String, relativePath: String) = picked[relativePath]
        override fun localStorageFile(relPath: String): File? = null
    }
    private val dir: File = Files.createTempDirectory("tags").toFile()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val queue = UploadQueueManager(backend, bridge, dir, minStagingHeadroomBytes = 0, retryDelaysMs = emptyList(), tagKeeper = TagKeeper(backend, scope))
    private val notices = java.util.concurrent.CopyOnWriteArrayList<UploadQueueEvent.BatchNotice>()

    @Before
    fun start() = runBlocking {
        scope.launch(Dispatchers.Unconfined) { queue.events.collect { if (it is UploadQueueEvent.BatchNotice) notices += it } }
        queue.onEngineReady()
    }

    @After
    fun stop() {
        queue.shutdown()
        scope.cancel()
        dir.deleteRecursively()
    }

    private fun put(remote: String, vararg files: Pair<String, String>) {
        val map = base.files.getOrPut(remote) { linkedMapOf() }
        for ((path, text) in files) {
            path.split('/').dropLast(1).runningReduce { a, b -> "$a/$b" }.forEach { map[it] = null }
            map[path] = text.toByteArray()
        }
    }

    private fun text(bytes: ByteArray?) = bytes?.decodeToString()?.removePrefix("\uFEFF")
    private fun entry(path: String, isDir: Boolean = false) = FileEntry(path.substringAfterLast('/'), path, 1, "", 0, isDir)

    private fun finish(id: String) = runBlocking {
        withTimeout(10_000) {
            val done = queue.batches.first { all -> all.any { it.id == id && !it.isActive } }.first { it.id == id }
            assertEquals(done.lastError, UploadBatchStatus.COMPLETED, done.status)
        }
        // The last word about a batch comes after its state.
        withTimeout(10_000) { while (notices.isEmpty()) delay(5) }
        delay(50)
    }

    @Test
    fun `a picked folder brings its tags`() {
        picked["a.jpg"] = "a".toByteArray()
        picked["b.jpg"] = "b".toByteArray()
        picked[".tags.csv"] = "file,favorite,beach\na.jpg,1,1\nb.jpg,1,\n".toByteArray()
        // Removed on the remote, so it doesn't come back.
        put("cloud", "Trip/.tags.csv" to "file,favorite,night\na.jpg,0,\nold.jpg,,1\n")
        finish(queue.enqueueSafFolder("tree", "cloud", ""))
        assertEquals("file,favorite,night,beach\na.jpg,0,,1\nb.jpg,1,,\nold.jpg,,1,\n", text(base.files["cloud"]!!["Trip/.tags.csv"]))
        assertEquals("a", text(base.files["cloud"]!!["Trip/a.jpg"]))
        assertFalse(notices.any { it.isError })

        // A list that is none of ours stays, and the files arrive all the same.
        notices.clear()
        put("cloud", "Trip/.tags.csv" to "something else")
        finish(queue.enqueueSafFolder("tree", "cloud", ""))
        assertEquals("something else", text(base.files["cloud"]!!["Trip/.tags.csv"]))
        assertTrue(notices.last().run { isError && "can't be read" in message })
    }

    @Test
    fun `files from this device bring their tags`() {
        put("local", "DCIM/a.jpg" to "a", "DCIM/b.jpg" to "b", "DCIM/c.jpg" to "c", "DCIM/.tags.csv" to "file,favorite\na.jpg,1\nc.jpg,1\n")
        finish(queue.enqueueLocalEntries(listOf(entry("DCIM/a.jpg"), entry("DCIM/b.jpg")), "cloud", "Photos"))
        assertEquals("file,favorite\na.jpg,1\n", text(base.files["cloud"]!!["Photos/.tags.csv"]))
        notices.clear()
        finish(queue.enqueueLocalEntries(listOf(entry("DCIM", isDir = true)), "cloud", ""))
        assertEquals("file,favorite\na.jpg,1\nc.jpg,1\n", text(base.files["cloud"]!!["DCIM/.tags.csv"]))
    }

    @Test
    fun `downloads bring their tags under the names that they get`() {
        put(
            "cloud", "P/a:1.jpg" to "x", "P/a_1.jpg" to "y", "P/Sub/s.jpg" to "s", "Q/a_1.jpg" to "q",
            "P/.tags.csv" to "file,favorite,night\na:1.jpg,1,\na_1.jpg,,1\n",
            "P/Sub/.tags.csv" to "file,beach\ns.jpg,0.5\n", "Q/.tags.csv" to "file,q\na_1.jpg,1\n"
        )
        // A whole folder, into a folder that was picked with the system and has tags already.
        picked["P/.tags.csv"] = "file,mine\na_1.jpg,1\n".toByteArray()
        finish(queue.enqueueRemoteDownload("cloud", "", listOf(entry("P", isDir = true)), destTreeUri = "tree"))
        assertEquals(setOf("P/.tags.csv", "P/a_1.jpg", "P/a_1 (1).jpg", "P/Sub/s.jpg", "P/Sub/.tags.csv"), picked.keys)
        assertEquals("file,mine,favorite,night\na_1 (1).jpg,,,1\na_1.jpg,1,1,\n", text(picked["P/.tags.csv"]))
        assertEquals("file,beach\ns.jpg,0.5\n", text(picked["P/Sub/.tags.csv"]))

        // Single files of two folders, into a plain folder.
        notices.clear()
        val target = File(dir, "target")
        finish(queue.enqueueRemoteDownload("cloud", "", listOf(entry("P/a_1.jpg"), entry("Q/a_1.jpg")), destLocalDirPath = target.path))
        assertEquals(setOf(".tags.csv", "a_1.jpg", "a_1 (1).jpg"), target.list()!!.toSet())
        assertEquals("file,night,q\na_1 (1).jpg,,1\na_1.jpg,1,\n", text(File(target, ".tags.csv").readBytes()))
    }

    @Test
    fun `folders bring their own tags`() {
        put("local", "DCIM/Trip/a.jpg" to "a", "DCIM/.tags.csv" to "file,favorite\nTrip,1\nTrip/,1\n")
        finish(queue.enqueueLocalEntries(listOf(entry("DCIM/Trip", isDir = true)), "cloud", "Photos"))
        assertEquals("file,favorite\nTrip/,1\n", text(base.files["cloud"]!!["Photos/.tags.csv"]))

        // Back, with names that the phone can't store.
        put(
            "cloud", "P/a:b/c:d/x.jpg" to "x", "P/a_b/y.jpg" to "y",
            "P/.tags.csv" to "file,favorite,night\na:b/,1,\na_b/,,1\n", "P/a:b/.tags.csv" to "file,beach\nc:d/,1\n"
        )
        notices.clear()
        val target = File(dir, "target")
        finish(queue.enqueueRemoteDownload("cloud", "", listOf(entry("P/a:b", isDir = true), entry("P/a_b", isDir = true)), destLocalDirPath = target.path))
        assertEquals("file,favorite,night\na_b (1)/,,1\na_b/,1,\n", text(File(target, ".tags.csv").readBytes()))
        assertEquals("file,beach\nc_d/,1\n", text(File(target, "a_b/.tags.csv").readBytes()))
        assertFalse(notices.any { it.isError })
    }
}
