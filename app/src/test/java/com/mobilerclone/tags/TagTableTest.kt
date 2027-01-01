package com.mobilerclone.tags

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The same rules, with the same examples, are tested in `tags.rs` of the desktop app. */
class TagTableTest {
    private fun set(file: String, tag: String, on: Boolean) = TagEdit.Set(file, tag, on)

    @Test
    fun `a table is read as it was written`() {
        val names = listOf("夏日旅行 上海.jpg", "a, b.jpg", "say \"hi\".txt", " space.jpg", "two\nlines.txt", "=1+1.jpg", "é;ü.png")
        val table = TagTable().with(
            names.map { set(it, "favorite", true) } + set(names[0], "海, 沙滩", true) + set(names[1], "favorite", false)
        )
        val csv = table.toCsv()
        assertTrue(csv, csv.startsWith("\uFEFFfile,favorite,\"海, 沙滩\"\n"))
        assertEquals(table, TagTable.parse(csv))
        assertTrue(table.has(names[0], "海, 沙滩") && !table.has(names[1], "favorite") && table.has(names[4], "Favorite"))
    }

    @Test
    fun `files of other programs are understood`() {
        // Excel in Germany, and numbers of a model.
        val excel = TagTable.parse("\uFEFFFile;beach;blurry;\r\na.jpg;0,85;1;\r\n\r\nb.jpg;;\r\n")
        assertEquals(0.85, excel.value("a.jpg", "beach"), 0.0)
        assertEquals(1.0, excel.value("a.jpg", "blurry"), 0.0)
        assertTrue(excel.tagsOf("b.jpg").isEmpty())
        assertTrue("stays as it was: $excel", "a.jpg;0,85;1\n" in excel.toCsv())
        val odd = TagTable.parse("file,x\na,2\nb,-1\nc,yes\nd,NaN\ne, 0.5 \nf,1e-1\ng,1f\nh,Infinity\n")
        assertEquals(listOf(1.0, 0.0, 0.0, 0.0, 0.5, 0.1, 0.0, 0.0), "abcdefgh".map { odd.value("$it", "x") })
        assertTrue(TagTable.parse("").isEmpty)
    }

    @Test
    fun `what can not be read is refused`() {
        val bad = listOf(
            "name,favorite\na.jpg,1\n",
            "file,favorite\n\"a.jpg,1\n",
            "file,favorite,Favorite\na.jpg,1,0\n",
            "file,,beach\na.jpg,1,0\n",
            "file,beach\na.jpg,1,1\n",
            "file,beach\n,1\n",
            "file,\uFFFD\uFFFD\na.jpg,1\n",
            "just some text"
        )
        for (text in bad) {
            try {
                TagTable.parse(text)
                fail(text)
            } catch (e: UnreadableTagsException) {
                assertTrue(e.message!!.startsWith(".tags.csv can't be read, "))
            }
        }
    }

    @Test
    fun `edits change only what they are about`() {
        var table = TagTable.parse("file,beach,score\na.jpg,0.4,0.123456789\nb.jpg,1,\n")
        table = table.with(listOf(set("a.jpg", "Beach", false), set("c.jpg", "beach", false), set("b.jpg", "new", true)))
        assertEquals("\uFEFFfile,beach,score,new\na.jpg,0,0.123456789,\nb.jpg,1,,1\n", table.toCsv())
        table = table.with(listOf(TagEdit.Rename("b.jpg", "z.jpg")))
        assertTrue(table.has("z.jpg", "new") && !table.has("b.jpg", "new"))

        // A tag that was removed here doesn't come back with an upload, but with a file that is moved here.
        val cells = listOf("beach" to "1", "score" to "0.9")
        table = table.with(listOf(TagEdit.Add("a.jpg", cells, replace = false)))
        assertEquals(listOf(0.0, 0.123456789), listOf("beach", "score").map { table.value("a.jpg", it) })
        table = table.with(listOf(TagEdit.Add("a.jpg", cells, replace = true)))
        assertEquals(listOf(1.0, 0.9), listOf("beach", "score").map { table.value("a.jpg", it) })

        assertFalse(table.isEmpty)
        table = table.with(listOf(TagEdit.Forget("a.jpg"), set("z.jpg", "beach", false), set("z.jpg", "new", false)))
        assertTrue(table.isEmpty)
    }

    @Test
    fun `names of tags`() {
        assertEquals("two words", cleanTag("  two   words "))
        assertNull(tagProblem("  two   words "))
        for (bad in listOf("", "  ", "File", "x".repeat(41))) assertNotNull(bad, tagProblem(bad))
    }

    @Test
    fun `conditions can be combined`() {
        val table = TagTable.parse("file,beach,blurry\na.jpg,0.9,0.1\nb.jpg,0.9,1\nc.jpg,0.2,\nd.jpg,0,0\n")
        fun found(filter: TagFilter) =
            listOf("a.jpg", "b.jpg", "c.jpg", "d.jpg", "new.jpg").filter { filter.matches(table, it) }.joinToString("") { it.take(1) }
        assertEquals("abc", found(TagFilter.has("Beach")))
        val both = TagFilter(listOf(TagCondition("beach", TagTest.Above(0.8)), TagCondition("blurry", TagTest.Below(0.3))))
        assertEquals("a", found(both))
        assertEquals("beach above 0.8 and blurry below 0.3", both.label)
        assertEquals("abcdn", found(both.copy(any = true)))
        assertEquals("abd", found(both.copy(any = true, onlyKnown = true)))
        val not = TagFilter(listOf(TagCondition("beach", TagTest.HasNot)))
        assertEquals("dn", found(not))
        assertNull(not.plainTags)
        assertTrue(not.matches(null, "x") && !TagFilter.has("beach").matches(null, "x"))
        assertEquals(listOf("beach"), TagFilter.has("beach").plainTags)
        val two = listOf("beach", "blurry")
        assertEquals("ab", found(TagFilter.has(two, any = false)))
        assertEquals("abc", found(TagFilter.has(two, any = true)))
        assertEquals("beach or blurry", TagFilter.has(two, any = true).label)
        assertEquals(TagFilter.has("beach"), TagFilter.has(two.take(1), any = true))
    }
}
