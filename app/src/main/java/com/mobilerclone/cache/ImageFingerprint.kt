package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import java.nio.ByteBuffer
import java.util.Base64
import kotlin.math.abs
import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable

/**
 * Fingerprints of pictures, by which the desktop app finds folders with the same pictures. It makes
 * the same ones (`fingerprint.rs`): a change here needs the same change there and a new [FILE].
 */
object ImageFingerprint {
    /**
     * A folder of its own inside `.img`: versions up to 0.3 delete every file in `.img` that they
     * don't know, but leave folders alone.
     */
    const val DIR = "fingerprints"
    const val FILE = "v1.json"

    /** How much brighter one part has to be than the next, in 16ths. Even areas would be noise. */
    private const val STEP = 24L
    private const val MIN_COARSE_BITS = 8
    private const val MIN_FINE_BITS = 12

    /**
     * Where the picture gets darker from one part to the next, and the colors of its quarters.
     * Empty for pictures with too little in them to tell them apart.
     */
    fun of(argb: IntArray, width: Int, height: Int): String =
        of(width, height) { y, row -> argb.copyInto(row, 0, y * width, (y + 1) * width) }

    /** Reads the picture row by row: all pixels of a large one don't fit into the memory of the app. */
    fun of(width: Int, height: Int, readRow: (y: Int, row: IntArray) -> Unit): String {
        if (width < 17 || height < 16) return ""
        val light = LongArray(9 * 8)
        val down = LongArray(8 * 9)
        val fine = LongArray(17 * 16)
        val colors = List(3) { LongArray(4) }
        val lightParts = Parts(width, height, 8, 9, light)
        val downParts = Parts(width, height, 9, 8, down)
        val fineParts = Parts(width, height, 16, 17, fine)
        val colorParts = colors.map { Parts(width, height, 2, 2, it) }
        val row = IntArray(width)
        for (y in 0 until height) {
            readRow(y, row)
            for (x in row.indices) {
                val value = luma(row[x])
                lightParts.add(x, y, value)
                downParts.add(x, y, value)
                fineParts.add(x, y, value)
                colorParts.forEachIndexed { c, parts -> parts.add(x, y, onWhite(row[x], 16 - 8 * c)) }
            }
        }
        (colorParts + lightParts + downParts + fineParts).forEach { it.average() }

        val bits = LongArray(6)
        fun set(word: Int, count: Int, isSet: (Int) -> Boolean) {
            for (i in 0 until count) bits[word] = (bits[word] shl 1) or (if (isSet(i)) 1L else 0L)
        }
        set(0, 64) { light[it / 8 * 9 + it % 8] > light[it / 8 * 9 + it % 8 + 1] + STEP }
        set(1, 64) { down[it] > down[it + 8] + STEP }
        for (word in 0 until 4) {
            set(2 + word, 64) {
                val at = (word * 64 + it) / 16 * 17 + (word * 64 + it) % 16
                fine[at] > fine[at + 1] + STEP
            }
        }
        val coarseBits = bits.take(2).sumOf { it.countOneBits() }
        val fineBits = bits.drop(2).sumOf { it.countOneBits() }
        if (coarseBits < MIN_COARSE_BITS || fineBits < MIN_FINE_BITS) return ""

        val raw = ByteBuffer.allocate(60)
        bits.forEach(raw::putLong)
        for (quarter in 0 until 4) colors.forEach { raw.put((it[quarter] / 16).toByte()) }
        return Base64.getEncoder().encodeToString(raw.array())
    }

    /** Pictures without a background are shown on white. */
    private fun onWhite(argb: Int, shift: Int): Int {
        val alpha = argb ushr 24
        return (((argb ushr shift) and 0xff) * alpha + 255 * (255 - alpha) + 127) / 255
    }

    private fun luma(argb: Int) =
        (299 * onWhite(argb, 16) + 587 * onWhite(argb, 8) + 114 * onWhite(argb, 0)) / 1000

    /** Averages of [rows] × [cols] parts of the picture, in 16ths. There are no more parts than pixels. */
    private class Parts(width: Int, height: Int, rows: Int, private val cols: Int, private val out: LongArray) {
        private val rowOf = partOf(height, rows)
        private val colOf = partOf(width, cols)
        private val counts = LongArray(out.size)

        fun add(x: Int, y: Int, value: Int) {
            val at = rowOf[y] * cols + colOf[x]
            out[at] += value.toLong()
            counts[at]++
        }

        fun average() {
            for (i in out.indices) out[i] = out[i] * 16 / counts[i]
        }

        private fun partOf(length: Int, parts: Int) = IntArray(length).also { of ->
            for (i in 0 until parts) of.fill(i, i * length / parts, (i + 1) * length / parts)
        }
    }
}

/** What a conversion tells about a picture. The size is that of the original, 0 when not known. */
data class ImagePrint(val print: String, val width: Int, val height: Int)

/** What is known about one picture. Counts as long as the file is the same. */
@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class PrintRecord(
    val size: Long,
    val time: Long,
    /** When the small copy was made, of which this is the fingerprint. */
    val made: Long,
    /** Empty for a picture with too little in it. */
    val print: String,
    @EncodeDefault(EncodeDefault.Mode.NEVER) val width: Int = 0,
    @EncodeDefault(EncodeDefault.Mode.NEVER) val height: Int = 0
) {
    fun describes(entry: FileEntry): Boolean =
        size == entry.size &&
            (abs(time - entry.modTimeMillis) <= MediaCacheManifest.MOD_TIME_TOLERANCE_MS || entry.modTimeMillis <= made)
}

/** The content of [ImageFingerprint.FILE]: records by file name. */
@Serializable
data class PrintFile(val images: Map<String, PrintRecord> = emptyMap())
