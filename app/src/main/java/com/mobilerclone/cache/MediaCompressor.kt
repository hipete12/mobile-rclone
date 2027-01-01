package com.mobilerclone.cache

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import androidx.annotation.OptIn
import androidx.media3.common.Effect
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Presentation
import androidx.media3.transformer.Composition
import androidx.media3.transformer.DefaultEncoderFactory
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.Effects
import androidx.media3.transformer.ExportException
import androidx.media3.transformer.ExportResult
import androidx.media3.transformer.Transformer
import androidx.media3.transformer.VideoEncoderSettings
import com.mobilerclone.ui.ImageThumbnailCache
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

data class CompressedOutput(
    val outputFile: File,
    val sizeBytes: Long,
    val mimeType: String
)

/**
 * Abstracted media compression engine so folder caching logic can be thoroughly unit-tested
 * on pure JVM without requiring Android hardware codecs.
 */
interface MediaCompressionEngine {
    suspend fun compressImage(
        sourceFile: File,
        destFile: File,
        algorithm: ImageCompressionAlgorithm,
        qualityPercent: Int,
        maxDimensionPx: Int
    ): CompressedOutput

    suspend fun extractVideoPoster(
        sourceFileOrUrl: String,
        isHttpUrl: Boolean,
        destFile: File,
        imageAlgorithm: ImageCompressionAlgorithm,
        qualityPercent: Int,
        maxDimensionPx: Int
    ): CompressedOutput?

    suspend fun compressVideo(
        sourceFile: File,
        destFile: File,
        algorithm: VideoCompressionAlgorithm,
        qualityPercent: Int,
        maxWidthPx: Int
    ): CompressedOutput

    /** The fingerprint of a picture, from its small [copy]. Null when it can't be read. */
    suspend fun fingerprint(copy: File, source: File): ImagePrint? = null
}

/**
 * Hardware-backed Android image & video compressor:
 * - Images: ImageDecoder (API 28+, preserves EXIF rotation & supports HEIC/AVIF/WebP/PNG/JPEG) +
 *   BitmapFactory fallback (API 26-27), encoding via WebP (Lossy/Lossless), JPEG, or PNG.
 * - Video posters: MediaMetadataRetriever supporting both local files and localhost HTTP Range URLs
 *   so huge remote videos get poster thumbnails without full download.
 * - Video transcoding: Jetpack Media3 Transformer with hardware MediaCodec H.264/H.265 encoding,
 *   configurable bitrate percentage & resolution capping, automatic H.265->H.264 fallback, and
 *   coroutine cancellation support.
 */
class AndroidMediaCompressor(
    private val context: Context
) : MediaCompressionEngine {

    /**
     * Decoded pictures fill the memory of the app, and phones have few video encoders. When more
     * files are converted at once, the others load or save in the meantime.
     */
    private val converters = Semaphore(MAX_CONVERTERS)
    private val memory = MemoryBudget(MAX_PICTURES_MB)

    override suspend fun compressImage(
        sourceFile: File,
        destFile: File,
        algorithm: ImageCompressionAlgorithm,
        qualityPercent: Int,
        maxDimensionPx: Int
    ): CompressedOutput = onConverter(Dispatchers.IO) {
        val targetMax = if (maxDimensionPx > 0) maxDimensionPx else MAX_DIMENSION_PX
        memory.use(decodedBytes(sourceFile, targetMax)) {
            compressDecoded(sourceFile, destFile, algorithm, qualityPercent, maxDimensionPx, targetMax)
        }
    }

    private fun compressDecoded(
        sourceFile: File,
        destFile: File,
        algorithm: ImageCompressionAlgorithm,
        qualityPercent: Int,
        maxDimensionPx: Int,
        targetMax: Int
    ): CompressedOutput {
        val decoded = ImageThumbnailCache.decodeSampledBitmap(sourceFile, targetMax)
            ?: throw IllegalStateException("Unable to decode image ${sourceFile.name}")

        val scaled = scaleBitmapIfNeeded(decoded, maxDimensionPx)
        if (scaled !== decoded) {
            decoded.recycle()
        }

        try {
            destFile.parentFile?.mkdirs()
            val quality = qualityPercent.coerceIn(MediaCacheConfig.MIN_QUALITY_PERCENT, MediaCacheConfig.MAX_QUALITY_PERCENT)
            encodeBitmap(scaled, destFile, algorithm, quality)
        } finally {
            scaled.recycle()
        }

        // Prevent size bloat if re-encoding an already-compact image of the same format made it larger.
        val srcExt = sourceFile.extension.lowercase()
        val sameFormat = (srcExt == algorithm.fileExtension) ||
            (srcExt == "jpeg" && algorithm == ImageCompressionAlgorithm.JPEG)
        if (sameFormat && sourceFile.length() > 0 && destFile.length() > sourceFile.length()) {
            sourceFile.copyTo(destFile, overwrite = true)
        }

        return CompressedOutput(
            outputFile = destFile,
            sizeBytes = destFile.length(),
            mimeType = algorithm.mimeType
        )
    }

    /** What decoding takes: the picture in its new size, and as much again while it is made smaller. */
    private fun decodedBytes(file: File, maxDimPx: Int): Long {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.absolutePath, bounds)
        val (w, h) = bounds.outWidth.toDouble() to bounds.outHeight.toDouble()
        // Not known for some formats. A square is the most it can be.
        if (w <= 0 || h <= 0) return 8L * maxDimPx * maxDimPx
        val scale = min(1.0, maxDimPx / max(w, h))
        return (w * scale * h * scale * 8).toLong()
    }

    override suspend fun fingerprint(copy: File, source: File): ImagePrint? = onConverter(Dispatchers.IO) {
        val (print, size) = memory.use(decodedBytes(copy, MAX_DIMENSION_PX)) {
            BitmapFactory.decodeFile(copy.absolutePath)?.let { bitmap ->
                val (w, h) = bitmap.width to bitmap.height
                val print = ImageFingerprint.of(w, h) { y, row -> bitmap.getPixels(row, 0, w, 0, y, w, 1) }
                bitmap.recycle()
                print to (w to h)
            }
        } ?: return@onConverter null
        val (width, height) = size
        val original = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(source.absolutePath, original)
        // The copy is upright, the file may say that it has to be turned.
        val isTurned = (original.outWidth > original.outHeight) != (width > height) && width != height
        val sides = listOf(original.outWidth, original.outHeight).map { it.coerceAtLeast(0) }
        val (w, h) = if (isTurned) sides.reversed() else sides
        ImagePrint(print, w, h)
    }

    override suspend fun extractVideoPoster(
        sourceFileOrUrl: String,
        isHttpUrl: Boolean,
        destFile: File,
        imageAlgorithm: ImageCompressionAlgorithm,
        qualityPercent: Int,
        maxDimensionPx: Int
    ): CompressedOutput? = onConverter(Dispatchers.IO) {
        val retriever = MediaMetadataRetriever()
        try {
            if (isHttpUrl) {
                retriever.setDataSource(sourceFileOrUrl, emptyMap())
            } else {
                retriever.setDataSource(sourceFileOrUrl)
            }

            val posterMax = if (maxDimensionPx > 0) min(maxDimensionPx, 720) else 720
            val rawFrame = extractRepresentativeFrame(retriever, posterMax) ?: return@onConverter null
            val scaled = scaleBitmapIfNeeded(rawFrame, posterMax)
            if (scaled !== rawFrame) {
                rawFrame.recycle()
            }
            try {
                destFile.parentFile?.mkdirs()
                val posterAlgo = if (imageAlgorithm == ImageCompressionAlgorithm.JPEG) {
                    ImageCompressionAlgorithm.JPEG
                } else {
                    ImageCompressionAlgorithm.WEBP_LOSSY
                }
                val quality = qualityPercent.coerceIn(MediaCacheConfig.MIN_QUALITY_PERCENT, MediaCacheConfig.MAX_QUALITY_PERCENT)
                encodeBitmap(scaled, destFile, posterAlgo, quality)
                CompressedOutput(
                    outputFile = destFile,
                    sizeBytes = destFile.length(),
                    mimeType = posterAlgo.mimeType
                )
            } finally {
                scaled.recycle()
            }
        } catch (_: Exception) {
            destFile.delete()
            null
        } finally {
            runCatching { retriever.release() }
        }
    }

    @OptIn(UnstableApi::class)
    override suspend fun compressVideo(
        sourceFile: File,
        destFile: File,
        algorithm: VideoCompressionAlgorithm,
        qualityPercent: Int,
        maxWidthPx: Int
    ): CompressedOutput = converters.withPermit {
        if (!algorithm.transcodesFullVideo) {
            throw IllegalArgumentException("Algorithm ${algorithm.name} does not transcode full video")
        }

        val probe = withContext(Dispatchers.IO) { probeVideo(sourceFile) }
        val targetBitrate = computeTargetVideoBitrate(
            sourceBitrateBps = probe.bitrateBps,
            qualityPercent = qualityPercent,
            isHevc = algorithm == VideoCompressionAlgorithm.H265_HEVC
        )
        val targetHeight = computeTargetHeight(
            srcWidth = probe.width,
            srcHeight = probe.height,
            maxShortSide = maxWidthPx
        )

        val primaryMime = when (algorithm) {
            VideoCompressionAlgorithm.H265_HEVC -> MimeTypes.VIDEO_H265
            else -> MimeTypes.VIDEO_H264
        }

        destFile.parentFile?.mkdirs()
        if (destFile.exists()) destFile.delete()

        val result = runCatching {
            runMedia3Transform(
                sourceFile = sourceFile,
                destFile = destFile,
                videoMimeType = primaryMime,
                targetBitrateBps = targetBitrate,
                targetHeight = targetHeight
            )
        }.recoverCatching { err ->
            // Gracefully fall back from H.265 to H.264 if this device lacks an HEVC hardware encoder.
            if (primaryMime == MimeTypes.VIDEO_H265) {
                if (destFile.exists()) destFile.delete()
                runMedia3Transform(
                    sourceFile = sourceFile,
                    destFile = destFile,
                    videoMimeType = MimeTypes.VIDEO_H264,
                    targetBitrateBps = computeTargetVideoBitrate(probe.bitrateBps, qualityPercent, isHevc = false),
                    targetHeight = targetHeight
                )
            } else {
                throw err
            }
        }.getOrThrow()

        // Size-bloat guard: if re-encoding didn't shrink an already-tiny MP4, keep the smaller source.
        if (sourceFile.extension.equals("mp4", ignoreCase = true) &&
            sourceFile.length() > 0 &&
            destFile.length() > sourceFile.length()
        ) {
            withContext(Dispatchers.IO) {
                sourceFile.copyTo(destFile, overwrite = true)
            }
        }

        result.copy(sizeBytes = destFile.length())
    }

    @OptIn(UnstableApi::class)
    private suspend fun runMedia3Transform(
        sourceFile: File,
        destFile: File,
        videoMimeType: String,
        targetBitrateBps: Int,
        targetHeight: Int?
    ): CompressedOutput = withContext(Dispatchers.Main) {
        suspendCancellableCoroutine { cont ->
            val videoEffects = buildList<Effect> {
                if (targetHeight != null && targetHeight >= 240) {
                    add(Presentation.createForHeight(targetHeight))
                }
            }
            val editedItem = EditedMediaItem.Builder(MediaItem.fromUri(Uri.fromFile(sourceFile)))
                .setEffects(Effects(emptyList(), videoEffects))
                .build()

            val encoderFactory = DefaultEncoderFactory.Builder(context)
                .setRequestedVideoEncoderSettings(
                    VideoEncoderSettings.Builder()
                        .setBitrate(targetBitrateBps)
                        .build()
                )
                .setEnableFallback(true)
                .build()

            val listener = object : Transformer.Listener {
                override fun onCompleted(composition: Composition, exportResult: ExportResult) {
                    if (cont.isActive) {
                        cont.resume(
                            CompressedOutput(
                                outputFile = destFile,
                                sizeBytes = destFile.length(),
                                mimeType = MimeTypes.VIDEO_MP4
                            )
                        )
                    }
                }

                override fun onError(
                    composition: Composition,
                    exportResult: ExportResult,
                    exportException: ExportException
                ) {
                    destFile.delete()
                    if (cont.isActive) {
                        cont.resumeWithException(exportException)
                    }
                }
            }

            val transformer = Transformer.Builder(context)
                .setVideoMimeType(videoMimeType)
                .setAudioMimeType(MimeTypes.AUDIO_AAC)
                .setEncoderFactory(encoderFactory)
                .addListener(listener)
                .build()

            cont.invokeOnCancellation {
                runCatching { transformer.cancel() }
                destFile.delete()
            }

            transformer.start(editedItem, destFile.absolutePath)
        }
    }

    private suspend fun <T> onConverter(dispatcher: CoroutineDispatcher, block: suspend CoroutineScope.() -> T): T =
        converters.withPermit { withContext(dispatcher, block) }

    private data class VideoProbe(
        val width: Int,
        val height: Int,
        val bitrateBps: Int
    )

    private fun probeVideo(file: File): VideoProbe {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(file.absolutePath)
            val w = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
            val h = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
            val br = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_BITRATE)?.toIntOrNull() ?: 0
            VideoProbe(w, h, br)
        } catch (_: Exception) {
            VideoProbe(0, 0, 0)
        } finally {
            runCatching { retriever.release() }
        }
    }

    private fun extractRepresentativeFrame(retriever: MediaMetadataRetriever, maxDimPx: Int): Bitmap? {
        val durationMs = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
        val targetUs = when {
            durationMs >= 3_000L -> 1_000_000L // 1 second in to skip black intro frames
            durationMs > 0L -> (durationMs * 500L) // midpoint
            else -> 0L
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            val scaled = runCatching {
                retriever.getScaledFrameAtTime(
                    targetUs,
                    MediaMetadataRetriever.OPTION_CLOSEST_SYNC,
                    maxDimPx,
                    maxDimPx
                )
            }.getOrNull()
            if (scaled != null) return scaled
        }
        return runCatching {
            retriever.getFrameAtTime(targetUs, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
        }.getOrNull() ?: runCatching {
            retriever.getFrameAtTime(0L, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
        }.getOrNull()
    }

    companion object {
        /** How many files the phone itself works on at the same moment. */
        const val MAX_CONVERTERS = 8

        /** The longest side of a copy in the size of the original. */
        private const val MAX_DIMENSION_PX = 8192

        /** The memory for the pictures among them. */
        private const val MAX_PICTURES_MB = 256

        internal fun scaleBitmapIfNeeded(bitmap: Bitmap, maxDimensionPx: Int): Bitmap {
            if (maxDimensionPx <= 0) return bitmap
            val longest = max(bitmap.width, bitmap.height)
            if (longest <= maxDimensionPx) return bitmap
            val scale = maxDimensionPx.toFloat() / longest.toFloat()
            val dstW = (bitmap.width * scale).roundToInt().coerceAtLeast(1)
            val dstH = (bitmap.height * scale).roundToInt().coerceAtLeast(1)
            return Bitmap.createScaledBitmap(bitmap, dstW, dstH, true)
        }

        internal fun encodeBitmap(
            bitmap: Bitmap,
            destFile: File,
            algorithm: ImageCompressionAlgorithm,
            qualityPercent: Int
        ) {
            val format: Bitmap.CompressFormat = when (algorithm) {
                ImageCompressionAlgorithm.JPEG -> Bitmap.CompressFormat.JPEG
                ImageCompressionAlgorithm.PNG -> Bitmap.CompressFormat.PNG
                ImageCompressionAlgorithm.WEBP_LOSSY -> {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        Bitmap.CompressFormat.WEBP_LOSSY
                    } else {
                        @Suppress("DEPRECATION")
                        Bitmap.CompressFormat.WEBP
                    }
                }
                ImageCompressionAlgorithm.WEBP_LOSSLESS -> {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        Bitmap.CompressFormat.WEBP_LOSSLESS
                    } else {
                        Bitmap.CompressFormat.PNG
                    }
                }
            }
            val effectiveQuality = if (algorithm == ImageCompressionAlgorithm.PNG) 100 else qualityPercent
            destFile.outputStream().use { out ->
                val ok = bitmap.compress(format, effectiveQuality, out)
                if (!ok) throw IllegalStateException("Bitmap compression failed for ${algorithm.name}")
            }
        }

        internal fun computeTargetVideoBitrate(
            sourceBitrateBps: Int,
            qualityPercent: Int,
            isHevc: Boolean
        ): Int {
            val q = qualityPercent.coerceIn(MediaCacheConfig.MIN_QUALITY_PERCENT, MediaCacheConfig.MAX_QUALITY_PERCENT) / 100.0
            val codecFactor = if (isHevc) 0.72 else 1.0
            val base = if (sourceBitrateBps > 0) sourceBitrateBps.toDouble() else 4_000_000.0
            return (base * q * codecFactor).roundToInt().coerceIn(250_000, 12_000_000)
        }

        internal fun computeTargetHeight(
            srcWidth: Int,
            srcHeight: Int,
            maxShortSide: Int
        ): Int? {
            if (maxShortSide <= 0) return null
            if (srcWidth <= 0 || srcHeight <= 0) return (maxShortSide and 1.inv()).coerceAtLeast(240)
            val shortSide = min(srcWidth, srcHeight)
            if (shortSide <= maxShortSide) return null
            val scale = maxShortSide.toDouble() / shortSide.toDouble()
            val scaledHeight = (srcHeight * scale).roundToInt()
            return (scaledHeight and 1.inv()).coerceAtLeast(240)
        }
    }
}
