package com.mobilerclone.tags

sealed interface TagTest {
    data object Has : TagTest
    data object HasNot : TagTest
    data class Above(val limit: Double) : TagTest
    data class Below(val limit: Double) : TagTest
}

data class TagCondition(val tag: String, val test: TagTest)

/** "0.85", and "1" for a whole number. */
fun tagNumber(value: Double): String = "$value".removeSuffix(".0")

/** Which files are shown. */
data class TagFilter(
    val conditions: List<TagCondition>,
    /** One condition is enough. */
    val any: Boolean = false,
    /** Leaves out files that nobody has given a value. They count as 0 otherwise. */
    val onlyKnown: Boolean = false
) {
    /** The tag, when that is all the filter asks for. */
    val singleTag: String? get() = conditions.singleOrNull()?.takeIf { it.test == TagTest.Has }?.tag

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
    }
}
