package com.mobilerclone.cache

/** Why a storage takes no small copies. */
enum class WriteRefusal(val label: String) {
    NOT_ALLOWED("writing is not allowed here"),
    FULL("this storage is full")
}

/**
 * Remembers where a storage refused to be written to, so that files aren't downloaded and converted
 * in vain. Refusals are forgotten after a while, because rights and free space change.
 */
internal class WriteRefusals(private val nowMillis: () -> Long = { System.nanoTime() / 1_000_000 }) {
    private val refused = HashMap<Pair<String, String>, Long>()
    private val accepted = HashMap<Pair<String, String>, Long>()
    private val full = HashMap<String, Long>()

    @Synchronized
    fun find(remote: String, folder: String): WriteRefusal? {
        forgetOld()
        if (remote in full) return WriteRefusal.FULL
        val isRefused = (remote to folder) in refused ||
            // Most remotes let one write everywhere or nowhere. Shared folders are the exception.
            refused.keys.count { it.first == remote } >= FOLDERS_FOR_ALL && accepted.keys.none { it.first == remote }
        return if (isRefused) WriteRefusal.NOT_ALLOWED else null
    }

    /** Something could not be written into a folder. [names] are left out of the [message]. */
    @Synchronized
    fun failed(remote: String, folder: String, message: String, names: List<String> = emptyList()) {
        forgetOld()
        when (classify(message, names + folder)) {
            WriteRefusal.FULL -> full[remote] = nowMillis()
            // Where other files can be written, it is only about this one.
            WriteRefusal.NOT_ALLOWED -> if ((remote to folder) !in accepted) refused[remote to folder] = nowMillis()
            null -> Unit
        }
    }

    @Synchronized
    fun worked(remote: String, folder: String) {
        accepted[remote to folder] = nowMillis()
        refused.remove(remote to folder)
    }

    @Synchronized
    fun forget(remote: String) {
        refused.keys.removeAll { it.first == remote }
        full.remove(remote)
    }

    private fun forgetOld() {
        val oldest = nowMillis() - KEPT_MILLIS
        for (times in listOf(refused, accepted, full)) times.values.removeAll { it < oldest }
    }

    companion object {
        const val KEPT_MILLIS = 10 * 60_000L
        private const val FOLDERS_FOR_ALL = 3

        private val FULL_WORDS = listOf(
            "storagequotaexceeded", "storage quota", "insufficient storage", "insufficientstorage",
            "insufficient space", "insufficient_space", "not enough space", "no space left",
            "quotalimitreached", "disk quota exceeded", "disk full"
        )

        // Google Drive and others answer "403" to those who ask too often. That passes.
        private val PASSING_WORDS = listOf(
            "rate limit", "ratelimit", "rate_limit", "too many", "toomany", "slow down", "slowdown",
            "quota", "try again", "retry"
        )
        private val REFUSED_WORDS = listOf(
            "read-only", "read only", "readonly", "permission denied", "access denied", "accessdenied",
            "access is denied", "sufficient permission", "insufficientpermission",
            "insufficientfilepermission", "insufficientparentpermission",
            "insufficient authentication scope", "no_write_permission", "forbidden",
            "method not allowed", "operation not supported"
        )

        /** Goes by words, because numbers such as 403 stand for too many things, and are in file names. */
        fun classify(message: String, names: List<String> = emptyList()): WriteRefusal? {
            var text = message.lowercase()
            for (name in names) if (name.length >= 5) text = text.replace(name.lowercase(), "")
            fun says(words: List<String>) = words.any { it in text }
            return when {
                says(FULL_WORDS) -> WriteRefusal.FULL
                says(PASSING_WORDS) -> null
                says(REFUSED_WORDS) -> WriteRefusal.NOT_ALLOWED
                else -> null
            }
        }
    }
}
