package com.mobilerclone.tags

import com.mobilerclone.rclone.FileEntry

sealed interface TagTest {
    data object Has : TagTest
    data object HasNot : TagTest
    data class Above(val limit: Double) : TagTest
    data class Below(val limit: Double) : TagTest
}

data class TagCondition(val tag: String, val test: TagTest)

/** "0.85", and "1" for a whole number. */
fun tagNumber(value: Double): String = "$value".removeSuffix(".0")

/** Which files and folders are shown. */
data class TagFilter(
    val conditions: List<TagCondition>,
    /** One condition is enough. */
    val any: Boolean = false,
    /** Leaves out files that nobody has given a value. They count as 0 otherwise. */
    val onlyKnown: Boolean = false
) {
    /** The tags, when having them is all the filter asks for. */
    val plainTags: List<String>? get() = conditions.map { it.tag }.takeIf { conditions.all { it.test == TagTest.Has } }

    /** Whether files without any tags fit too. */
    val fitsUntagged: Boolean get() = matches(null, "")

    /** [table] is the one of the folder the file is in. */
    fun matches(table: TagTable?, file: String): Boolean {
        fun meets(condition: TagCondition): Boolean {
            val value = table?.value(file, condition.tag) ?: 0.0
            val fits = when (val test = condition.test) {
                TagTest.Has -> value > 0.0
                TagTest.HasNot -> value <= 0.0
                is TagTest.Above -> value > test.limit
                is TagTest.Below -> value < test.limit
            }
            return fits && (!onlyKnown || table?.isKnown(file, condition.tag) == true)
        }
        return if (any) conditions.any(::meets) else conditions.all(::meets)
    }

    /** Folders without any tag are never shown: most have none, and "not blurry" is about pictures. */
    fun shows(table: TagTable?, entry: FileEntry): Boolean =
        matches(table, entry.rowName) && (!entry.isDir || table?.tagsOf(entry.rowName).orEmpty().isNotEmpty())

    /** For example "beach above 0.8 and not blurry". */
    val label: String
        get() = conditions.joinToString(if (any) " or " else " and ") { (tag, test) ->
            when (test) {
                TagTest.Has -> tag
                TagTest.HasNot -> "not $tag"
                is TagTest.Above -> "$tag above ${tagNumber(test.limit)}"
                is TagTest.Below -> "$tag below ${tagNumber(test.limit)}"
            }
        }

    companion object {
        fun has(tag: String) = TagFilter(listOf(TagCondition(tag, TagTest.Has)))

        /** Files with all of these tags, or with [any] of them. */
        fun has(tags: List<String>, any: Boolean) =
            TagFilter(tags.map { TagCondition(it, TagTest.Has) }, any = any && tags.size > 1)
    }
}
