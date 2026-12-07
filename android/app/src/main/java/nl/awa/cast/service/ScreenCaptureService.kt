package nl.awa.cast.service

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import nl.awa.cast.MainActivity
import nl.awa.cast.R

/**
 * Android 14 / 15 / 16+ compliant foreground service for Screen Mirroring (`mediaProjection`).
 *
 * Enforces the mandatory OS sequence:
 * 1. Receive `resultCode + data` from MediaProjection consent ActivityResult.
 * 2. Call `ServiceCompat.startForeground(..., FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION [| MICROPHONE])`.
 * 3. ONLY AFTER `startForeground()` succeeds, call `MediaProjectionManager.getMediaProjection()`.
 * 4. Register `MediaProjection.Callback` and tear down cleanly when `onStop()` fires from system UI.
 */
class ScreenCaptureService : Service() {

    private val mainHandler = Handler(Looper.getMainLooper())
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var activeProjection: MediaProjection? = null

    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            Log.i(TAG, "MediaProjection stopped by system or user status bar control")
            mainHandler.post {
                val revoked = onProjectionRevoked
                activeProjection = null
                currentProjection = null
                releaseLocks()
                runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
                stopSelf()
                revoked?.invoke()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                teardownProjection(notifyCallback = false)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_STOP_FROM_NOTIFICATION -> {
                teardownProjection(notifyCallback = true)
                stopSelf()
                return START_NOT_STICKY
            }
        }

        val resultCode = intent?.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED)
            ?: Activity.RESULT_CANCELED
        val resultData: Intent? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent?.getParcelableExtra(EXTRA_RESULT_DATA, Intent::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent?.getParcelableExtra(EXTRA_RESULT_DATA)
        }
        val withMic = intent?.getBooleanExtra(EXTRA_WITH_MICROPHONE, false) ?: false
        val hasMicPerm = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.RECORD_AUDIO
        ) == PackageManager.PERMISSION_GRANTED
        val includeMic = withMic && hasMicPerm

        val notification = buildNotification(includeMic)
        val serviceType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && includeMic) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION or
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            } else {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            }
        } else {
            0
        }

        // STEP 1 (MANDATORY on Android 14+): startForeground BEFORE getMediaProjection!
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, serviceType)
            acquireLocks()
        } catch (e: Exception) {
            Log.e(TAG, "Failed starting ScreenCaptureService foreground (includeMic=$includeMic)", e)
            notifyFailed(e.message ?: "Foreground service start failed")
            releaseLocks()
            stopSelf()
            return START_NOT_STICKY
        }

        if (resultCode != Activity.RESULT_OK || resultData == null) {
            Log.w(TAG, "Invalid MediaProjection consent resultCode=$resultCode data=${resultData != null}")
            notifyFailed("Invalid screen capture consent")
            teardownProjection(notifyCallback = false)
            stopSelf()
            return START_NOT_STICKY
        }

        // STEP 2: Obtain MediaProjection AFTER foreground service is active
        val projection = try {
            val mgr = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            mgr.getMediaProjection(resultCode, resultData)
        } catch (e: Exception) {
            Log.e(TAG, "getMediaProjection threw", e)
            notifyFailed(e.message ?: "getMediaProjection failed")
            teardownProjection(notifyCallback = false)
            stopSelf()
            return START_NOT_STICKY
        }

        if (projection == null) {
            Log.e(TAG, "getMediaProjection returned null")
            notifyFailed("MediaProjection unavailable")
            teardownProjection(notifyCallback = false)
            stopSelf()
            return START_NOT_STICKY
        }

        // STEP 3: Register MediaProjection.Callback (mandatory on Android 14+ before createVirtualDisplay)
        runCatching { activeProjection?.unregisterCallback(projectionCallback) }
        runCatching { activeProjection?.stop() }
        projection.registerCallback(projectionCallback, mainHandler)
        activeProjection = projection
        currentProjection = projection

        val ready = onProjectionReady
        onProjectionReady = null
        onProjectionFailed = null
        mainHandler.post { ready?.invoke(projection) }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        teardownProjection(notifyCallback = false)
        super.onDestroy()
    }

    private fun teardownProjection(notifyCallback: Boolean) {
        val proj = activeProjection
        activeProjection = null
        currentProjection = null
        if (proj != null) {
            runCatching { proj.unregisterCallback(projectionCallback) }
            runCatching { proj.stop() }
        }
        releaseLocks()
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        if (notifyCallback) {
            val revoked = onProjectionRevoked
            mainHandler.post { revoked?.invoke() }
        }
    }

    private fun notifyFailed(reason: String) {
        val failed = onProjectionFailed
        onProjectionReady = null
        onProjectionFailed = null
        mainHandler.post { failed?.invoke(reason) }
    }

    private fun acquireLocks() {
        if (wakeLock?.isHeld != true) {
            runCatching {
                val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
                wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "AWA:ScreenWakeLock").apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }.onFailure { Log.w(TAG, "Could not acquire ScreenWakeLock", it) }
        }
        if (wifiLock?.isHeld != true) {
            runCatching {
                val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
                val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    @Suppress("DEPRECATION")
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF
                }
                wifiLock = wm.createWifiLock(mode, "AWA:ScreenWifiLock").apply {
                    setReferenceCounted(false)
                    acquire()
                }
            }.onFailure { Log.w(TAG, "Could not acquire ScreenWifiLock", it) }
        }
    }

    private fun releaseLocks() {
        runCatching { if (wakeLock?.isHeld == true) wakeLock?.release() }
        wakeLock = null
        runCatching { if (wifiLock?.isHeld == true) wifiLock?.release() }
        wifiLock = null
    }

    private fun buildNotification(withMic: Boolean): Notification {
        ensureChannel()
        val launchIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pendingIntent = PendingIntent.getActivity(
            this,
            10,
            launchIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val stopIntent = Intent(this, ScreenCaptureService::class.java).apply {
            action = ACTION_STOP_FROM_NOTIFICATION
        }
        val stopPendingIntent = PendingIntent.getService(
            this,
            11,
            stopIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val text = if (withMic) {
            "Mirroring screen with audio"
        } else {
            "Mirroring screen in background"
        }
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle("AwaCast Screen Mirroring")
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(pendingIntent)
            .addAction(0, "Stop", stopPendingIntent)
            .build()
    }

    private fun ensureChannel() {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (manager.getNotificationChannel(CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Screen Mirroring",
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = "Required to capture and stream the device display"
            setShowBadge(false)
        }
        manager.createNotificationChannel(channel)
    }

    companion object {
        private const val TAG = "AWA-ScreenFGS"
        private const val CHANNEL_ID = "awa_screen_mirror_channel"
        private const val NOTIFICATION_ID = 1002
        private const val ACTION_START = "nl.awa.cast.action.START_SCREEN_FGS"
        private const val ACTION_STOP = "nl.awa.cast.action.STOP_SCREEN_FGS"
        private const val ACTION_STOP_FROM_NOTIFICATION = "nl.awa.cast.action.STOP_SCREEN_NOTIF"
        private const val EXTRA_RESULT_CODE = "result_code"
        private const val EXTRA_RESULT_DATA = "result_data"
        private const val EXTRA_WITH_MICROPHONE = "with_microphone"

        @Volatile
        var currentProjection: MediaProjection? = null
            private set

        @Volatile
        var onProjectionRevoked: (() -> Unit)? = null

        @Volatile
        private var onProjectionReady: ((MediaProjection) -> Unit)? = null

        @Volatile
        private var onProjectionFailed: ((String) -> Unit)? = null

        fun startForProjection(
            context: Context,
            resultCode: Int,
            data: Intent,
            withMicrophone: Boolean,
            onReady: (MediaProjection) -> Unit,
            onFailed: (String) -> Unit,
        ) {
            onProjectionReady = onReady
            onProjectionFailed = onFailed
            val intent = Intent(context, ScreenCaptureService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_RESULT_CODE, resultCode)
                putExtra(EXTRA_RESULT_DATA, data)
                putExtra(EXTRA_WITH_MICROPHONE, withMicrophone)
            }
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (e: Exception) {
                Log.e(TAG, "Could not launch ScreenCaptureService", e)
                onProjectionReady = null
                onProjectionFailed = null
                onFailed(e.message ?: "Could not start ScreenCaptureService")
            }
        }

        fun stop(context: Context) {
            onProjectionReady = null
            onProjectionFailed = null
            val intent = Intent(context, ScreenCaptureService::class.java).apply {
                action = ACTION_STOP
            }
            runCatching { context.stopService(intent) }
        }
    }
}
