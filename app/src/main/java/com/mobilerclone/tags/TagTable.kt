package com.mobilerclone.tags

import com.mobilerclone.rclone.FileEntry

const val TAGS_FILE_NAME = ".tags.csv"
const val FAVORITE = "favorite"
private const val FILE_COLUMN = "file"
private const val MAX_TAG_CHARS = 40
private const val BOM = '\uFEFF'

/** What a file or a folder is called in the table. Some storages can have both with one name. */
fun rowName(name: String, isDir: Boolean): String = if (isDir) "$name/" else name

val FileEntry.rowName: String get() = rowName(name, isDir)

fun isTagsFile(entry: FileEntry): Boolean = !entry.isDir && entry.name == TAGS_FILE_NAME

fun sameTag(a: String, b: String): Boolean = a.lowercase() == b.lowercase()

/** The file with the tags is something else or damaged. It must not be written, because what it says would be lost. */
class UnreadableTagsException(why: String) : Exception("$TAGS_FILE_NAME can't be read, $why")

/** The name of a tag as it is written. */
fun cleanTag(name: String): String = name.trim().split(Regex("\\s+")).joinToString(" ")

/** What is wrong with the name of a tag, or null. */
fun tagProblem(name: String): String? {
    val clean = cleanTag(name)
    return when {
        clean.isEmpty() -> "Type a name for the tag"
        clean.codePointCount(0, clean.length) > MAX_TAG_CHARS -> "Use $MAX_TAG_CHARS characters at most"
        clean.any(Char::isISOControl) -> "This name has characters that can't be used"
        sameTag(clean, FILE_COLUMN) -> "“file” is the name of the first column, so it can't be a tag"
        else -> null
    }
}

/** A change to the tags of one folder. */
sealed interface TagEdit {
    data class Set(val file: String, val tag: String, val on: Boolean) : TagEdit
    data class Rename(val from: String, val to: String) : TagEdit

    /** The file is gone. */
    data class Forget(val file: String) : TagEdit

    /**
     * The tags that a file had in another folder. With [replace] they win over what is known here,
     * otherwise they only fill what is empty, so that a tag that was removed doesn't come back.
     */
    data class Add(val file: String, val cells: List<Pair<String, String>>, val replace: Boolean) : TagEdit
}

private fun number(cell: String): Double {
    // Spreadsheets of many countries write 0,85.
    val text = cell.trim().replace(',', '.')
    if (text.any { it.isLetter() && it != 'e' && it != 'E' }) return 0.0
    val value = text.toDoubleOrNull() ?: 0.0
    return if (value.isFinite()) value.coerceIn(0.0, 1.0) else 0.0
}

/**
 * What the `.tags.csv` of a folder says: one row per file, one column per tag, and a number from 0 to 1
 * in between. The row of a folder has a slash at the end. Folders without tags in them have no such file. The desktop app reads and writes the same files.
 */
class TagTable private constructor(
    private val separator: Char,
    /** In the order of the columns. */
    val tags: List<String>,
    /** The cells of every file as they are written, one for each tag. An empty one counts as 0. */
    private val rows: Map<String, List<String>>
) {
    constructor() : this(',', emptyList(), emptyMap())

    private val columns: Map<String, Int> = tags.withIndex().associate { (i, tag) -> tag.lowercase() to i }

    override fun equals(other: Any?): Boolean =
        this === other || other is TagTable && separator == other.separator && tags == other.tags && rows == other.rows

    override fun hashCode(): Int = 31 * tags.hashCode() + rows.hashCode()

    val files: Set<String> get() = rows.keys

    /** Whether no file has any tag, so that no file is needed. */
    val isEmpty: Boolean get() = rows.values.all { row -> row.all { number(it) <= 0.0 } }

    private fun cell(file: String, tag: String): String? = columns[tag.lowercase()]?.let { rows[file]?.get(it) }

    /** From 0 to 1. */
    fun value(file: String, tag: String): Double = cell(file, tag)?.let(::number) ?: 0.0

    fun has(file: String, tag: String): Boolean = value(file, tag) > 0.0

    /** Whether anybody has said yes, no or something in between. */
    fun isKnown(file: String, tag: String): Boolean = !cell(file, tag).isNullOrBlank()

    /** What a file is tagged with. */
    fun tagsOf(file: String): List<Pair<String, Double>> =
        rows[file]?.let { row -> tags.zip(row.map(::number)).filter { it.second > 0.0 } }.orEmpty()

    /** The tags of a file, as [TagEdit.Add] takes them. */
    fun cells(file: String): List<Pair<String, String>> =
        rows[file]?.let { row -> tags.zip(row).filter { number(it.second) > 0.0 } }.orEmpty()

    /** Everything in the table, without replacing anything. */
    fun editsToAdd(): List<TagEdit.Add> =
        files.map { TagEdit.Add(it, cells(it), replace = false) }.filter { it.cells.isNotEmpty() }

    fun with(edits: List<TagEdit>): TagTable {
        if (edits.isEmpty()) return this
        val tags = tags.toMutableList()
        val columns = HashMap(columns)
        val rows = HashMap<String, MutableList<String>>()
        this.rows.forEach { (file, cells) -> rows[file] = cells.toMutableList() }

        fun known(file: String, tag: String) = columns[tag.lowercase()]?.let { rows[file]?.getOrNull(it) }
        fun put(file: String, tag: String, cell: String) {
            val i = columns.getOrPut(tag.lowercase()) { tags += tag; tags.lastIndex }
            val row = rows.getOrPut(file) { mutableListOf() }
            while (row.size < tags.size) row += ""
            row[i] = cell
        }
        for (edit in edits) {
            when (edit) {
                is TagEdit.Set -> if (edit.on) {
                    put(edit.file, edit.tag, "1")
                } else if (edit.tag.lowercase() in columns && edit.file in rows) {
                    // What isn't there needs no 0.
                    put(edit.file, edit.tag, "0")
                }
                is TagEdit.Rename -> rows.remove(edit.from)?.let { rows[edit.to] = it }
                is TagEdit.Forget -> rows.remove(edit.file)
                is TagEdit.Add -> for ((tag, cell) in edit.cells) {
                    if (edit.replace || known(edit.file, tag).isNullOrBlank()) put(edit.file, tag, cell)
                }
            }
        }
        rows.values.forEach { row -> while (row.size < tags.size) row += "" }
        return TagTable(separator, tags, rows)
    }

    fun toCsv(): String = buildString {
        // Excel takes a file without this mark for something else than UTF-8.
        append(BOM)
        fun line(first: String, cells: List<String>) {
            (listOf(first) + cells).forEachIndexed { i, cell ->
                if (i > 0) append(separator)
                val plain = cell.none { it == separator || it == '"' || it == '\n' || it == '\r' } && cell.trim() == cell
                if (plain) append(cell) else append('"').append(cell.replace("\"", "\"\"")).append('"')
            }
            append('\n')
        }
        line(FILE_COLUMN, tags)
        rows.keys.sorted().forEach { line(it, rows.getValue(it)) }
    }

    override fun toString(): String = toCsv()

    companion object {
        /** Throws [UnreadableTagsException] when the file is something else or damaged. */
        fun parse(content: String): TagTable {
            // What the engine puts in place of bytes that are no UTF-8.
            if ('\uFFFD' in content) throw UnreadableTagsException("it isn't saved as UTF-8 text")
            val text = content.removePrefix("$BOM")
            if (text.isBlank()) return TagTable()
            val firstLine = text.lineSequence().first()
            // The first of those that are there most often.
            val separator = listOf(',', ';', '\t').maxBy { c -> firstLine.count { it == c } }
            val records = readRecords(text, separator)
            val header = records.firstOrNull().orEmpty().toMutableList()
            if (header.isEmpty() || !sameTag(header[0].trim(), FILE_COLUMN)) {
                throw UnreadableTagsException("its first column isn't called “file”")
            }
            // Spreadsheets like to add empty columns.
            while (header.size > 1 && header.last().isBlank()) header.removeAt(header.lastIndex)
            val tags = header.drop(1).map(String::trim)
            val seen = HashSet<String>()
            for (tag in tags) {
                if (tag.isEmpty()) throw UnreadableTagsException("a column has no name")
                if (!seen.add(tag.lowercase())) throw UnreadableTagsException("two columns are called “$tag”")
            }
            val rows = HashMap<String, List<String>>()
            for (record in records.drop(1)) {
                val file = record[0]
                val cells = record.drop(1)
                if (cells.drop(tags.size).any(String::isNotBlank)) {
                    throw UnreadableTagsException("the row of “$file” has more cells than there are columns")
                }
                if (file.isEmpty()) {
                    if (cells.all(String::isBlank)) continue
                    throw UnreadableTagsException("a row has no file name")
                }
                val row = List(tags.size) { cells.getOrElse(it) { "" } }
                rows[file] = rows[file]?.zip(row) { known, cell -> if (number(cell) > number(known)) cell else known } ?: row
            }
            return TagTable(separator, tags, rows)
        }

        /** The cells of every line. Empty lines are left out. */
        private fun readRecords(text: String, separator: Char): List<List<String>> {
            val records = mutableListOf<List<String>>()
            var record = mutableListOf<String>()
            val cell = StringBuilder()
            var quoted = false
            fun endCell() {
                record += cell.toString()
                cell.setLength(0)
            }
            fun endRecord() {
                if (record.isEmpty() && cell.isEmpty()) return
                endCell()
                records += record
                record = mutableListOf()
            }
            var i = 0
            while (i < text.length) {
                val c = text[i++]
                when {
                    quoted && c == '"' && text.getOrNull(i) == '"' -> { cell.append(c); i++ }
                    quoted && c == '"' -> quoted = false
                    quoted -> cell.append(c)
                    c == '"' && cell.isEmpty() -> quoted = true
                    c == separator -> endCell()
                    c == '\n' || c == '\r' -> endRecord()
                    else -> cell.append(c)
                }
            }
            if (quoted) throw UnreadableTagsException("a quotation mark is never closed")
            endRecord()
            return records
        }
    }
}
