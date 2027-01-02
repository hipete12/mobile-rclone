package com.mobilerclone.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import com.mobilerclone.JobHold
import com.mobilerclone.MainActivity
import com.mobilerclone.MobileRcloneApp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.upload.UploadBatchStatus
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Foreground Service keeping active cross-remote transfers, resumable upload batches,
 * and localhost HTTP media streaming alive while the user watches video in external players
 * or backgrounds the app during uploads/copies/moves.
 */
class TransferAndStreamService : Service() {
    companion object {
        const val CHANNEL_ID = "mobile_rclone_bg_channel"
        const val NOTIFICATION_ID = 4101
        const val ACTION_START_STREAM = "com.mobilerclone.action.START_STREAM"
        const val ACTION_STOP_STREAM = "com.mobilerclone.action.STOP_STREAM"
        const val ACTION_SYNC_TRANSFERS = "com.mobilerclone.action.SYNC_TRANSFERS"
        const val EXTRA_STREAM_TITLE = "extra_stream_title"
        const val EXTRA_STREAM_TOKEN = "extra_stream_token"

        fun notifyStreamActive(context: Context, fileName: String, token: String = "") {
            val intent = Intent(context, TransferAndStreamService::class.java).apply {
                action = ACTION_START_STREAM
                putExtra(EXTRA_STREAM_TITLE, fileName)
                putExtra(EXTRA_STREAM_TOKEN, token)
            }
            // Not allowed when the app has just left the screen. The stream works without it.
            runCatching { context.startForegroundService(intent) }
        }

        fun notifyTransfersActive(context: Context) {
            val intent = Intent(context, TransferAndStreamService::class.java).apply {
                action = ACTION_SYNC_TRANSFERS
            }
            context.startForegroundService(intent)
        }

        fun stopStream(context: Context) {
            val intent = Intent(context, TransferAndStreamService::class.java).apply {
                action = ACTION_STOP_STREAM
            }
            runCatching { context.startService(intent) }
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var pollJob: Job? = null
    @Volatile
    private var activeStreamTitle: String? = null
    @Volatile
    private var activeStreamToken: String? = null

    /** The last start that has arrived here. */
    @Volatile
    private var lastStartId = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        when (intent?.action) {
            ACTION_START_STREAM -> {
                activeStreamTitle = intent.getStringExtra(EXTRA_STREAM_TITLE) ?: "Media stream"
                activeStreamToken = intent.getStringExtra(EXTRA_STREAM_TOKEN)?.takeIf { it.isNotBlank() }
                promoteForeground("Streaming $activeStreamTitle", "Stops when you close the video or come back to the app")
                startPollingTransfers()
            }
            ACTION_STOP_STREAM -> {
                endStream(revoke = true)
                startPollingTransfers()
            }
            ACTION_SYNC_TRANSFERS -> {
                promoteForeground("Running rclone transfers", "Monitoring background jobs…")
                startPollingTransfers()
            }
            // Restarted by the system: shows something only if there still is something to do.
            null -> startPollingTransfers()
        }
        return START_STICKY
    }

    /** Android 15 gives a service for transfers six hours a day, and ends an app that ignores this call. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        pollJob?.cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java)?.notify(
            NOTIFICATION_ID,
            buildNotification("Open the app to go on with your transfers", "Android stopped them after six hours in the background", ongoing = false)
        )
        stopUnlessStarted()
    }

    /**
     * Android ends the app when a service that was started for the foreground stops before it got there.
     * So it goes on when another start is on its way, which `stopSelf()` would not notice.
     */
    private fun stopUnlessStarted() = stopSelfResult(lastStartId)

    private fun endStream(revoke: Boolean) {
        val token = activeStreamToken
        activeStreamTitle = null
        activeStreamToken = null
        if (token == null) return
        val app = application as MobileRcloneApp
        app.onStreamEnded(token)
        if (revoke) scope.launch { runCatching { app.backend.revokeStream(token) } }
    }

    /** Looks at once, and then every second, until nothing is left to do. */
    private fun startPollingTransfers() {
        val previous = pollJob
        pollJob = scope.launch {
            previous?.cancelAndJoin()
            val app = application as MobileRcloneApp
            runCatching { app.ensureEngineInitialized() }
            while (isActive) {
                val jobs = runCatching { app.backend.listTransfers() }.getOrDefault(emptyList())
                val hold = app.jobs.hold.value
                // Nothing to stay awake for: suspended jobs go on when the user wants it, in the app.
                val isSuspended = hold == JobHold.SUSPENDED
                val running = jobs.filter { it.isUnfinished && !isSuspended }
                val activeBatches = app.uploadQueueManager.batches.value.filter { it.isActive && !isSuspended }
                val waitsForWifi = hold == JobHold.MOBILE_DATA && running.all { it.status == "pending" } &&
                    activeBatches.all { it.status == UploadBatchStatus.QUEUED }
                // The player was closed, or the stream was stopped in the app.
                activeStreamToken?.let { token ->
                    val stream = runCatching { app.backend.streamStatus(token) }.getOrNull()
                    if (stream != null && (!stream.known || stream.ended)) {
                        withContext(Dispatchers.Main) {
                            if (activeStreamToken == token) endStream(revoke = stream.known)
                        }
                    }
                }
                val streamName = activeStreamTitle

                ensureActive()
                if (running.isEmpty() && activeBatches.isEmpty() && streamName == null) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
                    stopUnlessStarted()
                    break
                }

                val primaryBatch = activeBatches.firstOrNull {
                    it.status == UploadBatchStatus.UPLOADING || it.status == UploadBatchStatus.PREPARING
                } ?: activeBatches.firstOrNull()

                val title = when {
                    primaryBatch != null -> when (primaryBatch.status) {
                        UploadBatchStatus.PREPARING ->
                            "Preparing ${primaryBatch.title}…"
                        UploadBatchStatus.QUEUED ->
                            "${if (primaryBatch.isDownload) "Download" else "Upload"} queued: ${primaryBatch.title} (${primaryBatch.completedFiles}/${primaryBatch.totalFiles})"
                        else ->
                            "${primaryBatch.verbPresent} ${primaryBatch.title} (${primaryBatch.completedFiles}/${primaryBatch.totalFiles} files)"
                    }
                    running.isNotEmpty() && streamName != null ->
                        "${running.size} transfer(s) & streaming $streamName"
                    running.isNotEmpty() ->
                        "Transferring ${running.size} item(s)…"
                    else ->
                        "Streaming $streamName"
                }

                val detail = when {
                    primaryBatch != null -> {
                        val parts = buildList {
                            primaryBatch.progressFraction?.let { add("${(it * 100f).roundToInt()}%") }
                            val spd = RcloneConfigHelper.formatSpeed(primaryBatch.speedBytesPerSec)
                            if (spd.isNotEmpty()) add(spd)
                            if (primaryBatch.activeFileName.isNotBlank()) {
                                add(primaryBatch.activeFileName)
                            } else if (primaryBatch.statusDetail.isNotBlank()) {
                                add(primaryBatch.statusDetail)
                            }
                        }
                        parts.joinToString(" • ").ifBlank { "Resumable transfer active" }
                    }
                    running.isNotEmpty() -> running.first().let {
                        "${it.operation.uppercase()}: ${it.srcRemote}:${it.srcPath} → ${it.dstRemote}:${it.dstPath}"
                    }
                    else -> "Stops when you close the video or come back to the app"
                }

                if (waitsForWifi && streamName == null) {
                    val count = running.size + activeBatches.size
                    updateNotification("Waiting for Wi-Fi", if (count == 1) "1 transfer goes on then" else "$count transfers go on then")
                    // Nothing changes until then, or until something else is started.
                    withTimeoutOrNull(10_000) { app.jobs.hold.first { it != JobHold.MOBILE_DATA } }
                    delay(1000)
                    continue
                }
                updateNotification(title, detail)
                delay(1000)
            }
        }
    }

    private fun promoteForeground(title: String, content: String) {
        val notification = buildNotification(title, content)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (err: IllegalStateException) {
            // Refused in the background, and after the six hours a day. What is running goes on for as
            // long as Android lets it, and an interrupted batch continues when the app is opened.
            Log.w("TransferService", "Not allowed in the foreground", err)
        }
    }

    private fun updateNotification(title: String, content: String) {
        val nm = getSystemService(NotificationManager::class.java)
        nm?.notify(NOTIFICATION_ID, buildNotification(title, content))
    }

    private fun buildNotification(title: String, content: String, ongoing: Boolean = true): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(content)
            .setOngoing(ongoing)
            .setContentIntent(openIntent)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        if (ongoing && activeStreamTitle != null) {
            val stopIntent = PendingIntent.getService(
                this,
                1,
                Intent(this, TransferAndStreamService::class.java).apply {
                    action = ACTION_STOP_STREAM
                },
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            )
            builder.addAction(android.R.drawable.ic_media_pause, "Stop Stream", stopIntent)
        }
        return builder.build()
    }

    private fun createChannel() {
        val nm = getSystemService(NotificationManager::class.java) ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Background Transfers & Streaming",
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = "Keeps rclone file transfers and media streaming active in the background"
        }
        nm.createNotificationChannel(channel)
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val app = application as? MobileRcloneApp
        app?.markTaskRemovedAndResetUi()
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}
