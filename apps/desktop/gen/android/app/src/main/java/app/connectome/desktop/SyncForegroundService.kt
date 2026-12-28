package app.connectome.desktop

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.view.View
import android.widget.RemoteViews
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

internal data class SyncNotificationPayload(
  val title: String,
  val text: String,
  val badge: String,
  val stageLabel: String,
  val lines: ArrayList<String>,
  val progress: Int,
  val max: Int,
  val indeterminate: Boolean,
  val stages: ArrayList<String>,
  val stageWeights: IntArray,
  val stageIndex: Int,
)

class SyncForegroundService : Service() {
  companion object {
    private const val CHANNEL_ID = "connectome_sync"
    private const val NOTIFICATION_ID = 4202
    private const val EXTRA_TITLE = "title"
    private const val EXTRA_TEXT = "text"
    private const val EXTRA_BADGE = "badge"
    private const val EXTRA_STAGE_LABEL = "stage_label"
    private const val EXTRA_LINES = "lines"
    private const val EXTRA_PROGRESS = "progress"
    private const val EXTRA_MAX = "max"
    private const val EXTRA_INDETERMINATE = "indeterminate"
    private const val EXTRA_STAGES = "stages"
    private const val EXTRA_STAGE_WEIGHTS = "stage_weights"
    private const val EXTRA_STAGE_INDEX = "stage_index"
    private const val WAKELOCK_TIMEOUT_MS = 30L * 60L * 1000L

    @Volatile private var running = false
    @Volatile private var wavePhase = 0f

    internal fun update(context: Context, payload: SyncNotificationPayload) {
      ensureChannel(context)
      wavePhase = (wavePhase + 0.85f) % (Math.PI.toFloat() * 2f)
      val notification = buildOngoingNotification(context, payload)
      if (running) {
        postNotification(context, NOTIFICATION_ID, notification)
        return
      }
      val intent = Intent(context, SyncForegroundService::class.java)
        .putExtra(EXTRA_TITLE, payload.title)
        .putExtra(EXTRA_TEXT, payload.text)
        .putExtra(EXTRA_BADGE, payload.badge)
        .putExtra(EXTRA_STAGE_LABEL, payload.stageLabel)
        .putStringArrayListExtra(EXTRA_LINES, payload.lines)
        .putExtra(EXTRA_PROGRESS, payload.progress)
        .putExtra(EXTRA_MAX, payload.max)
        .putExtra(EXTRA_INDETERMINATE, payload.indeterminate)
        .putStringArrayListExtra(EXTRA_STAGES, payload.stages)
        .putExtra(EXTRA_STAGE_WEIGHTS, payload.stageWeights)
        .putExtra(EXTRA_STAGE_INDEX, payload.stageIndex)
      try {
        ContextCompat.startForegroundService(context, intent)
      } catch (_: Exception) {
        // Android 12+ may disallow FGS start from background; keep status visible via normal notification.
        postNotification(context, NOTIFICATION_ID, notification)
      }
    }

    fun stop(context: Context) {
      running = false
      try {
        context.stopService(Intent(context, SyncForegroundService::class.java))
      } catch (_: Exception) {
      }
      try {
        val mgr = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        mgr?.cancel(NOTIFICATION_ID)
      } catch (_: Exception) {
      }
    }

    fun showResult(
      context: Context,
      notificationId: Int,
      title: String,
      text: String,
      isError: Boolean,
    ) {
      if (!canPostNotifications(context)) return
      ensureChannel(context)
      val notification = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(
          if (isError) android.R.drawable.stat_notify_error
          else R.drawable.ic_sync_notify,
        )
        .setContentTitle(title)
        .setContentText(text)
        .setStyle(NotificationCompat.BigTextStyle().bigText(text))
        .setContentIntent(openAppIntent(context))
        .setAutoCancel(true)
        .setOngoing(false)
        .setSilent(true)
        .setPriority(NotificationCompat.PRIORITY_LOW)
        .build()
      postNotification(context, notificationId, notification)
    }

    private fun canPostNotifications(context: Context): Boolean {
      if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return false
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        return ContextCompat.checkSelfPermission(
          context,
          Manifest.permission.POST_NOTIFICATIONS,
        ) == PackageManager.PERMISSION_GRANTED
      }
      return true
    }

    private fun postNotification(context: Context, id: Int, notification: Notification) {
      if (!canPostNotifications(context)) return
      try {
        val mgr = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        mgr.notify(id, notification)
      } catch (_: SecurityException) {
      } catch (_: Exception) {
      }
    }

    private fun ensureChannel(context: Context) {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val mgr = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        val ch = NotificationChannel(
          CHANNEL_ID,
          "Синхронизация",
          NotificationManager.IMPORTANCE_LOW,
        ).apply {
          description = "Прогресс и этапы синхронизации чатов и Filen в фоне"
          setShowBadge(false)
        }
        mgr.createNotificationChannel(ch)
      }
    }

    private fun openAppIntent(context: Context): PendingIntent {
      val launch = Intent(context, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val flags = PendingIntent.FLAG_UPDATE_CURRENT or
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) PendingIntent.FLAG_IMMUTABLE else 0
      return PendingIntent.getActivity(context, 0, launch, flags)
    }

    private fun isNightMode(context: Context): Boolean {
      val mode = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
      return mode == Configuration.UI_MODE_NIGHT_YES
    }

    private fun buildOngoingNotification(
      context: Context,
      payload: SyncNotificationPayload,
    ): Notification {
      if (Build.VERSION.SDK_INT >= 36) {
        return buildAndroid16ProgressNotification(context, payload)
      }
      return buildWavyCustomNotification(context, payload)
    }

    @androidx.annotation.RequiresApi(36)
    private fun buildAndroid16ProgressNotification(
      context: Context,
      payload: SyncNotificationPayload,
    ): Notification {
      val dark = isNightMode(context)
      val doneColor = if (dark) Color.parseColor("#FFFFFF") else Color.parseColor("#0F1011")
      val activeColor = if (dark) Color.parseColor("#BFC2C7") else Color.parseColor("#3D4046")
      val futureColor = if (dark) Color.parseColor("#3A3D44") else Color.parseColor("#D4D7DD")

      val weights = if (payload.stageWeights.isNotEmpty()) payload.stageWeights else intArrayOf(100)
      val totalWeight = weights.sum().takeIf { it > 0 } ?: 100
      val safeMax = if (payload.max > 0) payload.max else 100
      val scaledProgress = ((payload.progress.toLong() * totalWeight.toLong()) / safeMax.toLong())
        .toInt()
        .coerceIn(0, totalWeight)

      val trackerIcon = Icon.createWithResource(context, R.drawable.ic_sync_tracker).apply {
        setTint(doneColor)
      }

      val style = Notification.ProgressStyle()
        .setStyledByProgress(true)
        .setProgressIndeterminate(payload.indeterminate)
        .setProgress(scaledProgress)
        .setProgressTrackerIcon(trackerIcon)

      var acc = 0
      for (i in weights.indices) {
        val len = weights[i].coerceAtLeast(1)
        val segColor = when {
          i < payload.stageIndex -> doneColor
          i == payload.stageIndex -> activeColor
          else -> futureColor
        }
        style.addProgressSegment(Notification.ProgressStyle.Segment(len).setColor(segColor))
        if (i < weights.size - 1) {
          acc += len
          val pointColor = if (scaledProgress >= acc) doneColor else futureColor
          style.addProgressPoint(Notification.ProgressStyle.Point(acc).setColor(pointColor))
        }
      }

      val bodyText = if (payload.lines.size > 1) {
        payload.lines.joinToString("\n")
      } else {
        payload.text
      }

      val builder = Notification.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_sync_notify)
        .setContentTitle(payload.title)
        .setContentText(bodyText)
        .setContentIntent(openAppIntent(context))
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setCategory(Notification.CATEGORY_PROGRESS)
        .setStyle(style)

      if (payload.stageLabel.isNotBlank()) {
        builder.setSubText(payload.stageLabel)
      }
      if (payload.badge.isNotBlank()) {
        builder.setShortCriticalText(payload.badge)
      }

      return builder.build()
    }

    private fun buildWavyCustomNotification(
      context: Context,
      payload: SyncNotificationPayload,
    ): Notification {
      val dark = isNightMode(context)
      val titleColor = if (dark) Color.parseColor("#FFFFFF") else Color.parseColor("#0F1011")
      val textColor = if (dark) Color.parseColor("#BFC2C7") else Color.parseColor("#4B4D50")
      val mutedColor = if (dark) Color.parseColor("#7E8289") else Color.parseColor("#808389")

      val weights = if (payload.stageWeights.isNotEmpty()) payload.stageWeights else intArrayOf(100)
      val waveBmp = WavyProgressRenderer.render(
        progress = payload.progress,
        max = payload.max,
        stageWeights = weights,
        darkTheme = dark,
        phase = wavePhase,
      )

      val collapsed = RemoteViews(context.packageName, R.layout.notification_sync_collapsed).apply {
        setTextViewText(R.id.sync_title, payload.title)
        setTextColor(R.id.sync_title, titleColor)
        setTextViewText(R.id.sync_badge, payload.badge)
        setTextColor(R.id.sync_badge, titleColor)
        setTextViewText(R.id.sync_text, payload.text)
        setTextColor(R.id.sync_text, textColor)
        setImageViewBitmap(R.id.sync_wave_bar, waveBmp)
      }

      val expandedText = if (payload.lines.size > 1) {
        payload.lines.joinToString("\n")
      } else {
        payload.text
      }

      val expanded = RemoteViews(context.packageName, R.layout.notification_sync_expanded).apply {
        setTextViewText(R.id.sync_title, payload.title)
        setTextColor(R.id.sync_title, titleColor)
        setTextViewText(R.id.sync_badge, payload.badge)
        setTextColor(R.id.sync_badge, titleColor)
        setTextViewText(R.id.sync_stage_label, payload.stageLabel)
        setTextColor(R.id.sync_stage_label, mutedColor)
        setViewVisibility(
          R.id.sync_stage_label,
          if (payload.stageLabel.isNotBlank()) View.VISIBLE else View.GONE,
        )
        setTextViewText(R.id.sync_text, expandedText)
        setTextColor(R.id.sync_text, textColor)
        setImageViewBitmap(R.id.sync_wave_bar, waveBmp)

        val stageIds = intArrayOf(
          R.id.sync_stage_0,
          R.id.sync_stage_1,
          R.id.sync_stage_2,
          R.id.sync_stage_3,
        )
        if (payload.stages.isEmpty()) {
          setViewVisibility(R.id.sync_stages_row, View.GONE)
        } else {
          setViewVisibility(R.id.sync_stages_row, View.VISIBLE)
          for (i in stageIds.indices) {
            if (i < payload.stages.size) {
              setViewVisibility(stageIds[i], View.VISIBLE)
              val label = when {
                i < payload.stageIndex -> "✓ ${payload.stages[i]}"
                i == payload.stageIndex -> "● ${payload.stages[i]}"
                else -> payload.stages[i]
              }
              setTextViewText(stageIds[i], label)
              setTextColor(
                stageIds[i],
                when {
                  i <= payload.stageIndex -> titleColor
                  else -> mutedColor
                },
              )
            } else {
              setViewVisibility(stageIds[i], View.GONE)
            }
          }
        }
      }

      return NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_sync_notify)
        .setContentTitle(payload.title)
        .setContentText(payload.text)
        .setContentIntent(openAppIntent(context))
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setSilent(true)
        .setPriority(NotificationCompat.PRIORITY_LOW)
        .setCategory(NotificationCompat.CATEGORY_PROGRESS)
        .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        .setStyle(NotificationCompat.DecoratedCustomViewStyle())
        .setCustomContentView(collapsed)
        .setCustomBigContentView(expanded)
        .build()
    }
  }

  private var wakeLock: PowerManager.WakeLock? = null

  override fun onCreate() {
    super.onCreate()
    ensureChannel(this)
    val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
    wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "connectome:sync")?.apply {
      setReferenceCounted(false)
      acquire(WAKELOCK_TIMEOUT_MS)
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val payload = SyncNotificationPayload(
      title = intent?.getStringExtra(EXTRA_TITLE).orEmpty().ifBlank { "Синхронизация Connectome" },
      text = intent?.getStringExtra(EXTRA_TEXT).orEmpty().ifBlank { "Выполняется синхронизация…" },
      badge = intent?.getStringExtra(EXTRA_BADGE).orEmpty(),
      stageLabel = intent?.getStringExtra(EXTRA_STAGE_LABEL).orEmpty(),
      lines = intent?.getStringArrayListExtra(EXTRA_LINES) ?: arrayListOf(),
      progress = intent?.getIntExtra(EXTRA_PROGRESS, 0) ?: 0,
      max = intent?.getIntExtra(EXTRA_MAX, 100) ?: 100,
      indeterminate = intent?.getBooleanExtra(EXTRA_INDETERMINATE, false) ?: false,
      stages = intent?.getStringArrayListExtra(EXTRA_STAGES) ?: arrayListOf(),
      stageWeights = intent?.getIntArrayExtra(EXTRA_STAGE_WEIGHTS) ?: intArrayOf(100),
      stageIndex = intent?.getIntExtra(EXTRA_STAGE_INDEX, 0) ?: 0,
    )

    val notification = buildOngoingNotification(this, payload)
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
      } else {
        startForeground(NOTIFICATION_ID, notification)
      }
      running = true
    } catch (_: Exception) {
      running = false
      postNotification(this, NOTIFICATION_ID, notification)
      stopSelf()
    }
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    running = false
    try {
      wakeLock?.let { if (it.isHeld) it.release() }
    } catch (_: Exception) {
    }
    wakeLock = null
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null
}
