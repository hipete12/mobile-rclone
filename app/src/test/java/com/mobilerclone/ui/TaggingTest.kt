package com.mobilerclone.ui

import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneException
import com.mobilerclone.tags.TagCondition
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagTest
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The storage that one or more devices use. Files that are not there are reported as by the real one. */
private class Cloud(val base: FakeRcloneBackend = FakeRcloneBackend()) : RcloneBackend by base {
    val writes = mutableListOf<String>()
    val lists = mutableListOf<String>()
    var slowMs = 0L

    /** Tells about a whole tree at once, as S3 does. */
    var listsTrees = false
    var hasBuckets = false

    override suspend fun topIsBuckets(name: String) = hasBuckets

    val files = base.files.getOrPut("cloud") { linkedMapOf() }

    fun put(vararg paths: String) = paths.forEach { path ->
        path.split('/').dropLast(1).runningReduce { a, b -> "$a/$b" }.forEach { files[it] = null }
        files[path] = path.toByteArray()
    }

    fun tags(folder: String = ""): String? = files["$folder/.tags.csv".trimStart('/')]?.decodeToString()?.removePrefix("\uFEFF")

    override suspend fun list(remote: String, path: String): List<FileEntry> {
        lists += path
        delay(slowMs)
        // Every write is a new version of the file.
        return base.list(remote, path).map { if (it.isDir) it else it.copy(modTimeMillis = files[it.path].contentHashCode().toLong()) }
    }

    override suspend fun findFolders(remote: String, path: String, name: String, onSeen: (Int) -> Unit): List<String>? {
        if (!listsTrees) return null
        onSeen(files.count { (file, data) -> data == null && (file == path || file.startsWith("$path/")) })
        delay(slowMs)
        return files.keys.filter { it.endsWith("/$name") && it.startsWith("$path/") }.map { it.removeSuffix("/$name") }
    }

    override suspend fun writeText(remote: String, path: String, content: String) {
        writes += path
        base.writeText(remote, path, content)
    }

    override suspend fun rename(remote: String, oldPath: String, newPath: String, isDir: Boolean) =
        if (files.containsKey(oldPath)) base.rename(remote, oldPath, newPath, isDir) else throw RcloneException("object not found")
}

@OptIn(ExperimentalCoroutinesApi::class)
class TaggingTest {
    private fun TestScope.device(cloud: Cloud, path: String = "", max: Int = MAX_SUBFOLDER_FILES, known: MutableList<String> = mutableListOf()): MainController {
        val controller = MainController(
            cloud, dispatcher = StandardTestDispatcher(testScheduler), maxSubfolderFiles = max,
            initialKnownTags = known.toList(), onKnownTagsChanged = { known.clear(); known += it }
        )
        controller.start()
        advanceUntilIdle()
        controller.openRemote("cloud", path)
        advanceUntilIdle()
        return controller
    }

    private val MainController.now get() = state.value
    private fun MainController.entry(name: String) = now.entries.first { it.name == name }
    private val MainController.shown get() = now.visibleEntries.map { it.name }

    @Test
    fun `a file with tags is only there while something is tagged`() = runTest {
        val cloud = Cloud().apply { put("a.jpg", "b.jpg", "c.txt") }
        val known = mutableListOf<String>()
        val phone = device(cloud, known = known)
        assertNull(cloud.tags())

        // The star reacts at once, and several taps are saved together.
        phone.tagging.toggleFavorite(phone.entry("a.jpg"))
        phone.tagging.set(listOf(phone.entry("a.jpg"), phone.entry("b.jpg")), " at the  beach ", on = true)
        assertTrue(phone.now.tags.isFavorite(phone.entry("a.jpg")))
        assertTrue(cloud.writes.isEmpty())
        advanceUntilIdle()
        assertEquals(listOf(".tags.csv"), cloud.writes)
        assertEquals("file,favorite,at the beach\na.jpg,1,1\nb.jpg,,1\n", cloud.tags())
        assertEquals(listOf("favorite", "at the beach"), known)
        // It is not shown between the files.
        phone.refreshCurrentDirectory()
        advanceUntilIdle()
        assertEquals(listOf("a.jpg", "b.jpg", "c.txt"), phone.shown)
        assertEquals(listOf("at the beach"), phone.now.tags.otherTags(phone.entry("a.jpg")))

        // Removing writes a 0, and the last one removes the file.
        phone.tagging.toggleFavorite(phone.entry("a.jpg"))
        advanceUntilIdle()
        assertEquals("file,favorite,at the beach\na.jpg,0,1\nb.jpg,,1\n", cloud.tags())
        phone.tagging.set(phone.now.entries, "at the beach", on = false)
        advanceUntilIdle()
        assertNull(cloud.tags())
        assertEquals(listOf("at the beach", "favorite").sorted(), phone.now.tags.run { listed + suggested }.sorted())
        phone.dispose()
    }

    @Test
    fun `two devices do not undo each other`() = runTest {
        val cloud = Cloud().apply { put("a.jpg", "b.jpg") }
        val phone = device(cloud)
        val tablet = device(cloud)
        phone.tagging.set(listOf(phone.entry("a.jpg")), "beach", on = true)
        advanceUntilIdle()
        // It does not know of that tag yet.
        tablet.tagging.toggleFavorite(tablet.entry("b.jpg"))
        advanceUntilIdle()
        assertEquals("file,beach,favorite\na.jpg,1,\nb.jpg,,1\n", cloud.tags())
        assertEquals(listOf("beach"), tablet.now.tags.otherTags(tablet.entry("a.jpg")))
        assertFalse(phone.now.tags.isFavorite(phone.entry("b.jpg")))
        phone.refreshCurrentDirectory()
        advanceUntilIdle()
        assertTrue(phone.now.tags.isFavorite(phone.entry("b.jpg")))
        phone.dispose()
        tablet.dispose()
    }

    @Test
    fun `a file that can not be read is never written`() = runTest {
        val cloud = Cloud().apply { put("a.jpg"); files[".tags.csv"] = "my own list\n".toByteArray() }
        val phone = device(cloud)
        assertEquals(1, phone.now.tags.errors.size)
        phone.tagging.toggleFavorite(phone.entry("a.jpg"))
        advanceUntilIdle()
        assertTrue(phone.now.errorMessage!!.startsWith("Nothing was changed"))
        assertFalse(phone.now.tags.isFavorite(phone.entry("a.jpg")))
        assertEquals("my own list\n", cloud.tags())
        assertTrue(cloud.writes.isEmpty())
        phone.dispose()
    }

    @Test
    fun `a change is saved after the app is left`() = runTest {
        val cloud = Cloud().apply { put("a.jpg") }
        val phone = device(cloud)
        phone.tagging.toggleFavorite(phone.entry("a.jpg"))
        phone.dispose()
        advanceUntilIdle()
        assertEquals("file,favorite\na.jpg,1\n", cloud.tags())
    }

    @Test
    fun `filtering and sorting by tags`() = runTest {
        val cloud = Cloud().apply {
            put("a.jpg", "b.jpg", "c.jpg", "d.jpg", "Folder/x.jpg")
            files[".tags.csv"] = "file,beach,blurry\na.jpg,0.2,\nb.jpg,0.9,1\nc.jpg,0.95,0.1\n".toByteArray()
        }
        val phone = device(cloud)
        assertEquals(listOf("Folder", "a.jpg", "b.jpg", "c.jpg", "d.jpg"), phone.shown)
        assertEquals(listOf("beach 0.2"), phone.now.tags.otherTags(phone.entry("a.jpg")))
        phone.tagging.sortBy("beach")
        assertEquals(listOf("Folder", "c.jpg", "b.jpg", "a.jpg", "d.jpg"), phone.shown)
        phone.setSortOrder(SortOrder.NAME_DESC)
        assertEquals(listOf("Folder", "d.jpg", "c.jpg", "b.jpg", "a.jpg"), phone.shown)

        // What a filter hides is not selected, copied or deleted.
        phone.setSortOrder(SortOrder.NAME_ASC)
        phone.selectAllVisible()
        phone.filterByTags(TagFilter.has("beach"))
        assertEquals(listOf("a.jpg", "b.jpg", "c.jpg"), phone.shown)
        assertEquals(5, phone.now.countWithoutTagFilter)
        assertEquals(setOf("a.jpg", "b.jpg", "c.jpg"), phone.now.selectedPaths)
        phone.filterByTags(TagFilter(listOf(TagCondition("beach", TagTest.Above(0.8)), TagCondition("blurry", TagTest.Below(0.3)))))
        assertEquals(listOf("c.jpg"), phone.shown)
        phone.copySelectionToClipboard(ClipboardMode.COPY)
        assertEquals(listOf("c.jpg"), phone.now.clipboard!!.items.map { it.entry.name })
        // The viewer goes only through these.
        phone.openImageViewer(phone.entry("c.jpg"))
        assertEquals(1, phone.now.imageViewer!!.entries.size)
        phone.closeImageViewer()

        // It ends with the folder.
        phone.navigateToPath("Folder")
        advanceUntilIdle()
        assertNull(phone.now.tags.filter)
        assertEquals(listOf("x.jpg"), phone.shown)
        assertEquals(listOf("beach", "blurry"), phone.now.tags.suggested)
        phone.tagging.forgetSuggestion("Beach")
        assertEquals(listOf("blurry"), phone.now.tags.suggested)

        phone.setSortOrder(SortOrder.RANDOM)
        phone.navigateUp()
        advanceUntilIdle()
        val orders = List(20) { phone.setSortOrder(SortOrder.RANDOM); phone.shown }
        assertTrue(orders.distinct().size > 3)
        assertTrue(orders.all { it.first() == "Folder" && it.toSet().size == 5 })
        phone.dispose()
    }

    @Test
    fun `tags go along with files`() = runTest {
        val cloud = Cloud().apply {
            put("In/a.jpg", "In/b.jpg", "In/c.jpg", "Out/old.jpg", "Out/Trip/t.jpg", "In/Trip/t.jpg", "In/Trip/u.jpg")
            files["In/.tags.csv"] = "file,favorite\na.jpg,1\nb.jpg,1\nc.jpg,0\n".toByteArray()
            files["In/Trip/.tags.csv"] = "file,beach\nu.jpg,1\n".toByteArray()
            files["Out/Trip/.tags.csv"] = "file,night\nt.jpg,1\n".toByteArray()
        }
        val phone = device(cloud, "In")
        phone.renameEntry(phone.entry("a.jpg"), "é.jpg")
        advanceUntilIdle()
        assertTrue(phone.now.tags.isFavorite(phone.entry("é.jpg")))
        assertEquals("file,favorite\nb.jpg,1\nc.jpg,0\né.jpg,1\n", cloud.tags("In"))

        // Moved with a change that was not saved yet, and over a folder with tags of its own.
        phone.tagging.set(listOf(phone.entry("b.jpg")), "beach", on = true)
        phone.toggleSelection(phone.entry("b.jpg"))
        phone.toggleSelection(phone.entry("Trip"))
        phone.copySelectionToClipboard(ClipboardMode.CUT)
        phone.navigateToPath("Out")
        advanceUntilIdle()
        phone.pasteClipboardHere()
        advanceUntilIdle()
        assertEquals("file,favorite,beach\nb.jpg,1,1\n", cloud.tags("Out"))
        assertEquals("file,favorite,beach\nc.jpg,0,\né.jpg,1,\n", cloud.tags("In"))
        assertEquals("file,beach,night\nt.jpg,,1\nu.jpg,1,\n", cloud.tags("Out/Trip"))
        assertTrue(phone.now.tags.isFavorite(phone.entry("b.jpg")))

        phone.copySelectionToClipboard(ClipboardMode.COPY, phone.entry("b.jpg"))
        phone.navigateToPath("In")
        advanceUntilIdle()
        phone.pasteClipboardHere()
        advanceUntilIdle()
        assertTrue(cloud.tags("In")!!.contains("b.jpg,1,1\n") && cloud.tags("Out")!!.contains("b.jpg,1,1\n"))

        phone.deleteEntries(phone.now.entries.filter { it.name.endsWith(".jpg") })
        advanceUntilIdle()
        assertNull(cloud.tags("In"))
        assertNull(phone.now.errorMessage)
        phone.dispose()
    }

    @Test
    fun `folders have tags of their own`() = runTest {
        // Some storages can have a file and a folder with one name.
        val cloud = Cloud().apply {
            put("In/Trip/t.jpg", "In/Other/o.jpg", "In/x.jpg", "Out/y.jpg")
            files["In/.tags.csv"] = "file,beach,blurry\nTrip,1,1\nx.jpg,,1\n".toByteArray()
            files["In/Trip/.tags.csv"] = "file,night\nt.jpg,1\n".toByteArray()
        }
        val phone = device(cloud, "In")
        assertTrue(phone.now.tags.otherTags(phone.entry("Trip")).isEmpty())
        phone.tagging.set(listOf(phone.entry("Trip")), "beach", on = true)
        phone.tagging.toggleFavorite(phone.entry("Trip"))
        assertTrue(phone.now.tags.isFavorite(phone.entry("Trip")))
        advanceUntilIdle()
        assertEquals("file,beach,blurry,favorite\nTrip,1,1,\nTrip/,1,,1\nx.jpg,,1,\n", cloud.tags("In"))

        // The filter shows the folder, and not what is in it. One without any tag never fits.
        phone.filterByTags(TagFilter.has("beach"))
        assertEquals(listOf("Trip"), phone.shown)
        phone.filterByTags(TagFilter(listOf(TagCondition("blurry", TagTest.HasNot))))
        assertEquals(listOf("Trip"), phone.shown)
        phone.filterByTags(TagFilter.has("beach"), inSubfolders = true)
        advanceUntilIdle()
        assertTrue(phone.shown.isEmpty())
        phone.showSubfolders(false)
        advanceUntilIdle()

        // They go along when it is renamed, copied and moved.
        phone.renameEntry(phone.entry("Trip"), "Trip 2")
        advanceUntilIdle()
        assertEquals("file,beach,blurry,favorite\nTrip,1,1,\nTrip 2/,1,,1\nx.jpg,,1,\n", cloud.tags("In"))
        assertEquals("file,night\nt.jpg,1\n", cloud.tags("In/Trip 2"))
        for (mode in listOf(ClipboardMode.COPY, ClipboardMode.CUT)) {
            phone.navigateToPath("In")
            advanceUntilIdle()
            phone.copySelectionToClipboard(mode, phone.entry("Trip 2"))
            phone.navigateToPath("Out")
            advanceUntilIdle()
            phone.pasteClipboardHere()
            advanceUntilIdle()
            assertEquals("file,beach,favorite\nTrip 2/,1,1\n", cloud.tags("Out"))
            assertEquals(mode == ClipboardMode.COPY, "Trip 2/" in cloud.tags("In")!!)
            phone.deleteEntries(listOf(phone.entry("Trip 2")))
            advanceUntilIdle()
            assertNull(cloud.tags("Out"))
        }
        assertNull(phone.now.errorMessage)
        phone.dispose()
    }

    @Test
    fun `buckets can not have tags`() = runTest {
        val cloud = Cloud().apply { put("photos/1.jpg", "old/2.jpg"); hasBuckets = true }
        val phone = device(cloud)
        phone.tagging.toggleFavorite(phone.entry("photos"))
        advanceUntilIdle()
        assertTrue(phone.now.errorMessage!!.startsWith("The tags were not saved: the folders here are buckets"))
        assertFalse(phone.now.tags.isFavorite(phone.entry("photos")))
        assertTrue(cloud.writes.isEmpty())
        phone.clearMessages()
        phone.deleteEntries(listOf(phone.entry("old")))
        advanceUntilIdle()
        assertNull(phone.now.errorMessage)
        phone.dispose()
    }

    @Test
    fun `the grid can show what is in subfolders`() = runTest {
        val cloud = Cloud().apply {
            put("Top/z.jpg", "Top/B/1.jpg", "Top/B/same.jpg", "Top/a/same.jpg", "Top/a/Deep/2.mp4", "Top/a/notes.txt", "Top/.img/z.jpg.webp", "Top/Empty/x.txt", "Other/o.jpg")
            files["Top/a/.tags.csv"] = "file,favorite\nsame.jpg,1\n".toByteArray()
        }
        val phone = device(cloud, "Top")
        phone.showSubfolders(true)
        advanceUntilIdle()
        val all = listOf("Top/z.jpg", "Top/a/same.jpg", "Top/a/Deep/2.mp4", "Top/B/1.jpg", "Top/B/same.jpg")
        fun paths() = phone.now.visibleEntries.map { it.path }
        assertEquals(all, paths())
        assertEquals(ExplorerViewMode.GRID, phone.now.viewMode)
        assertEquals(setOf("Top", "Top/a", "Top/a/Deep", "Top/B", "Top/Empty"), phone.now.subfolders!!.folders)
        assertFalse(phone.now.subfolders!!.isRunning)
        assertFalse("Other" in cloud.lists.drop(3))

        // All favorites of the tree.
        phone.filterByTags(TagFilter.has("favorite"))
        assertEquals(listOf("Top/a/same.jpg"), paths())
        phone.tagging.toggleFavorite(phone.now.entries.first { it.path == "Top/B/1.jpg" })
        advanceUntilIdle()
        assertEquals(listOf("Top/a/same.jpg", "Top/B/1.jpg"), paths())
        assertEquals("file,favorite\n1.jpg,1\n", cloud.tags("Top/B"))
        phone.filterByTags(null)

        // Random, and by folder again.
        val mixed = List(20) { phone.setSortOrder(SortOrder.RANDOM); paths() }
        assertTrue(mixed.distinct().size > 3 && mixed.all { it.toSet() == all.toSet() })
        phone.setSortOrder(SortOrder.NAME_ASC)
        assertEquals(all, paths())

        // After a change only the folders it was in are read again.
        cloud.lists.clear()
        phone.deleteEntries(phone.now.entries.filter { it.path == "Top/B/1.jpg" })
        advanceUntilIdle()
        assertEquals(all - "Top/B/1.jpg", paths())
        assertEquals(setOf("Top", "Top/B"), cloud.lists.toSet())
        assertNull(cloud.tags("Top/B"))

        // Files with one name from two folders are both kept.
        phone.now.entries.filter { it.name == "same.jpg" }.forEach(phone::toggleSelection)
        phone.copySelectionToClipboard(ClipboardMode.COPY)
        phone.navigateToPath("Other")
        advanceUntilIdle()
        assertNull(phone.now.subfolders)
        phone.pasteClipboardHere()
        advanceUntilIdle()
        assertEquals(listOf("o.jpg", "same (1).jpg", "same.jpg"), phone.shown.sorted())
        assertEquals("file,favorite\nsame.jpg,1\n", cloud.tags("Other"))

        // The folder alone again.
        phone.navigateToPath("Top")
        advanceUntilIdle()
        phone.showSubfolders(true)
        phone.showSubfolders(false)
        advanceUntilIdle()
        assertEquals(setOf("B", "a", "Empty", "z.jpg"), phone.shown.toSet())
        phone.dispose()
    }

    @Test
    fun `a tag can be searched for in a whole tree`() = runTest {
        for (listsTrees in listOf(false, true)) {
            val cloud = Cloud().apply {
                repeat(20) { folder -> repeat(5) { put("T/0/%02d/$it.jpg".format(folder)) } }
                put("T/A/1.jpg", "T/A/in/3.jpg", "T/b/4.jpg", "T/b/5.mp4", "T/b/n.txt", "T/c/6.jpg", "U/7.jpg")
                files["T/A/in/.tags.csv"] = "file,beach,night\n3.jpg,1,1\n".toByteArray()
                files["T/b/.tags.csv"] = "file,beach,night\n4.jpg,1,0\n5.mp4,,1\nn.txt,1,1\n".toByteArray()
                this.listsTrees = listsTrees
            }
            val phone = device(cloud, "T", max = 12)
            fun paths() = phone.now.visibleEntries.map { it.path }

            // The tag is chosen before anything below is loaded. The limit is only for what fits.
            cloud.lists.clear()
            phone.filterByTags(TagFilter.has("beach"), inSubfolders = true)
            advanceUntilIdle()
            assertEquals(listOf("T/A/in/3.jpg", "T/b/4.jpg"), paths())
            assertEquals(2, phone.now.entries.size)
            assertTrue(phone.now.subfolders!!.run { !isFull && !isRunning && folderCount == 26 })
            assertEquals(if (listsTrees) 2 else 26, cloud.lists.size)
            assertEquals(ExplorerViewMode.GRID, phone.now.viewMode)

            // Another filter is another search. All of the tags, or any of them.
            phone.filterByTags(TagFilter.has(listOf("beach", "night"), any = false))
            advanceUntilIdle()
            assertEquals(listOf("T/A/in/3.jpg"), paths())
            phone.filterByTags(TagFilter.has(listOf("beach", "night"), any = true))
            advanceUntilIdle()
            assertEquals(listOf("T/A/in/3.jpg", "T/b/4.jpg", "T/b/5.mp4"), paths())

            // A change reads only the folders that it is about.
            cloud.lists.clear()
            phone.deleteEntries(phone.now.entries.filter { it.path == "T/b/4.jpg" })
            advanceUntilIdle()
            assertEquals(listOf("T/A/in/3.jpg", "T/b/5.mp4"), paths())
            assertTrue("${cloud.lists}", cloud.lists.toSet() == if (listsTrees) setOf("T/b") else setOf("T", "T/b"))

            // Files without tags fit too, so every folder is read.
            phone.filterByTags(TagFilter(listOf(TagCondition("night", TagTest.HasNot))))
            advanceUntilIdle()
            assertTrue(phone.now.subfolders!!.isFull)

            // Back in the folder, nothing is filtered.
            phone.showSubfolders(false)
            advanceUntilIdle()
            assertNull(phone.now.tags.filter)
            assertEquals(setOf("0", "A", "b", "c"), phone.shown.toSet())

            // A search can be stopped while the storage is still asked.
            cloud.slowMs = 1000
            phone.filterByTags(TagFilter.has("beach"), inSubfolders = true)
            advanceTimeBy(500)
            phone.stopSubfolderSearch()
            advanceUntilIdle()
            assertTrue(phone.now.subfolders!!.run { wasStopped && !isRunning })
            assertTrue(phone.now.entries.isEmpty())
            phone.filterByTags(TagFilter.has("night"), inSubfolders = false)
            advanceUntilIdle()
            assertNull(phone.now.subfolders)
            assertEquals("night", phone.now.tags.filter!!.label)
            phone.dispose()
        }
    }

    @Test
    fun `very many pictures are cut off and a search can be stopped`() = runTest {
        val cloud = Cloud().apply { repeat(20) { folder -> repeat(5) { put("T/%02d/$it.jpg".format(folder)) } } }
        val phone = device(cloud, "T", max = 12)
        phone.showSubfolders(true)
        advanceUntilIdle()
        assertEquals(12, phone.now.entries.size)
        assertTrue(phone.now.subfolders!!.run { isFull && !isRunning })
        assertEquals("T/02/1.jpg", phone.now.visibleEntries.last().path)
        phone.dispose()

        val slow = device(cloud, "T")
        cloud.slowMs = 1000
        slow.showSubfolders(true)
        advanceTimeBy(2500)
        val found = slow.now.entries.size
        assertTrue("$found", found in 1..99 && slow.now.subfolders!!.isRunning)
        // Those that come while searching follow at the end.
        slow.setSortOrder(SortOrder.RANDOM)
        val before = slow.now.visibleEntries
        advanceTimeBy(1000)
        assertTrue(slow.now.visibleEntries.size > before.size)
        assertEquals(before, slow.now.visibleEntries.take(before.size))
        slow.stopSubfolderSearch()
        val stopped = slow.now.entries.size
        advanceUntilIdle()
        assertEquals(stopped, slow.now.entries.size)
        assertTrue(slow.now.subfolders!!.run { wasStopped && !isRunning })

        cloud.slowMs = 0
        slow.refreshCurrentDirectory()
        advanceUntilIdle()
        assertEquals(100, slow.now.entries.size)
        slow.dispose()
    }

    @Test
    fun `a folder that can not be read does not end the search`() = runTest {
        val cloud = Cloud().apply { put("T/a/1.jpg", "T/b/2.jpg") }
        val broken = object : RcloneBackend by cloud {
            override suspend fun list(remote: String, path: String): List<FileEntry> =
                if (path == "T/a") throw RcloneException("permission denied") else cloud.list(remote, path)
        }
        val phone = MainController(broken, dispatcher = StandardTestDispatcher(testScheduler))
        phone.start()
        advanceUntilIdle()
        phone.openRemote("cloud", "T")
        advanceUntilIdle()
        phone.showSubfolders(true)
        advanceUntilIdle()
        assertEquals(listOf("2.jpg"), phone.shown)
        assertEquals(mapOf("T/a" to "permission denied"), phone.now.subfolders!!.failed)
        phone.dispose()
    }
}
