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
import androidx.core.app.NotificationCompat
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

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
            context.startForegroundService(intent)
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
    private var activeStreamTitle: String? = null
    private var activeStreamToken: String? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START_STREAM -> {
                activeStreamTitle = intent.getStringExtra(EXTRA_STREAM_TITLE) ?: "Media stream"
                activeStreamToken = intent.getStringExtra(EXTRA_STREAM_TOKEN)?.takeIf { it.isNotBlank() }
                promoteForeground("Streaming $activeStreamTitle", "Local HTTP range stream active")
                startPollingTransfers()
            }
            ACTION_STOP_STREAM -> {
                val tok = activeStreamToken
                activeStreamTitle = null
                activeStreamToken = null
                if (!tok.isNullOrBlank()) {
                    val app = application as MobileRcloneApp
                    scope.launch { runCatching { app.backend.revokeStream(tok) } }
                }
                startPollingTransfers()
            }
            ACTION_SYNC_TRANSFERS, null -> {
                promoteForeground("Running rclone transfers", "Monitoring background jobs…")
                startPollingTransfers()
            }
        }
        return START_STICKY
    }

    private fun startPollingTransfers() {
        if (pollJob?.isActive == true) return
        pollJob = scope.launch {
            val app = application as MobileRcloneApp
            runCatching { app.ensureEngineInitialized() }
            while (isActive) {
                val jobs = runCatching { app.backend.listTransfers() }.getOrDefault(emptyList())
                val running = jobs.filter { it.status == "running" || it.status == "pending" }
                val activeBatches = app.uploadQueueManager.batches.value.filter { it.isActive }
                val streamName = activeStreamTitle

                if (running.isEmpty() && activeBatches.isEmpty() && streamName == null) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelf()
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
                    else -> "Localhost range server active — returns stop automatically"
                }

                updateNotification(title, detail)
                delay(1000)
            }
        }
    }

    private fun promoteForeground(title: String, content: String) {
        val notification = buildNotification(title, content)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun updateNotification(title: String, content: String) {
        val nm = getSystemService(NotificationManager::class.java)
        nm?.notify(NOTIFICATION_ID, buildNotification(title, content))
    }

    private fun buildNotification(title: String, content: String): Notification {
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
            .setOngoing(true)
            .setContentIntent(openIntent)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        if (activeStreamTitle != null) {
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
