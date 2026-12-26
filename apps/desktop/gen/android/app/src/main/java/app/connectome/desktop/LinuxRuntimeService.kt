package app.connectome.desktop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

class LinuxRuntimeService : Service() {
  companion object {
    private const val CHANNEL_ID = "connectome_linux_runtime"
    private const val NOTIFICATION_ID = 4201
    private const val EXTRA_TEXT = "text"
    private const val WAKELOCK_TIMEOUT_MS = 60L * 60L * 1000L

    fun start(context: Context, text: String = "Локальный Linux (proot) активен") {
      try {
        val intent = Intent(context, LinuxRuntimeService::class.java).putExtra(EXTRA_TEXT, text)
        ContextCompat.startForegroundService(context, intent)
      } catch (_: Exception) {
      }
    }

    fun stop(context: Context) {
      try {
        context.stopService(Intent(context, LinuxRuntimeService::class.java))
      } catch (_: Exception) {
      }
    }
  }

  private var wakeLock: PowerManager.WakeLock? = null

  override fun onCreate() {
    super.onCreate()
    ensureChannel()
    val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
    wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "connectome:proot")?.apply {
      setReferenceCounted(false)
      acquire(WAKELOCK_TIMEOUT_MS)
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val text = intent?.getStringExtra(EXTRA_TEXT).orEmpty().ifBlank { "Локальный Linux (proot) активен" }
    val notification = buildNotification(text)
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
      } else {
        startForeground(NOTIFICATION_ID, notification)
      }
    } catch (_: Exception) {
      stopSelf()
    }
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    try {
      wakeLock?.let { if (it.isHeld) it.release() }
    } catch (_: Exception) {
    }
    wakeLock = null
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null

  private fun ensureChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
      val ch = NotificationChannel(
        CHANNEL_ID,
        "Linux Runtime (proot)",
        NotificationManager.IMPORTANCE_LOW,
      ).apply {
        description = "Удерживает процессы CLI-агентов и stdio MCP активными в фоне"
        setShowBadge(false)
      }
      mgr.createNotificationChannel(ch)
    }
  }

  private fun buildNotification(text: String): Notification {
    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(android.R.drawable.ic_menu_manage)
      .setContentTitle("Connectome Linux")
      .setContentText(text)
      .setOngoing(true)
      .setSilent(true)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .build()
  }
}
