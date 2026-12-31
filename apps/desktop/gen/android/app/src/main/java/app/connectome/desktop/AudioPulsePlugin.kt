package app.connectome.desktop

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.media.audiofx.Visualizer
import android.os.SystemClock
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.util.Locale
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.pow

@TauriPlugin
class AudioPulsePlugin(private val activity: Activity) : Plugin(activity) {
  companion object {
    const val REQ_RECORD_AUDIO = 4205
    @Volatile
    private var activeInstance: AudioPulsePlugin? = null

    fun onPermissionResult(granted: Boolean) {
      val inst = activeInstance ?: return
      if (granted && inst.wanted) {
        inst.activity.runOnUiThread { inst.startVisualizer() }
      }
    }

    fun onHostPause() {
      val inst = activeInstance ?: return
      inst.paused = true
      inst.stopVisualizer(emitZero = true)
    }

    fun onHostResume() {
      val inst = activeInstance ?: return
      inst.paused = false
      if (inst.wanted) {
        inst.activity.runOnUiThread { inst.ensureRunning() }
      }
    }

    fun onHostDestroy() {
      val inst = activeInstance ?: return
      inst.wanted = false
      inst.stopVisualizer(emitZero = false)
      activeInstance = null
    }
  }

  init {
    activeInstance = this
  }

  @Volatile
  private var wanted = false
  @Volatile
  private var paused = false
  private var permissionRequested = false
  private var visualizer: Visualizer? = null

  private var smoothBass = 0f
  private var smoothMid = 0f
  private var smoothHigh = 0f
  private var smoothLevel = 0f
  private var bassAvg = 0.08f
  private var bassFloor = 0f
  private var bassCeil = 0.25f
  private var prevBass = 0f
  private var peakEnv = 0.30f
  private var beatHold = 0f
  private var lastBeatMs = 0L
  private var lastFrameMs = 0L
  private var lastEmitMs = 0L
  private var wasActive = false

  @Command
  fun setEnabled(invoke: Invoke) {
    val enabled = invoke.getArgs().getBoolean("enabled", false)
    wanted = enabled
    activeInstance = this
    activity.runOnUiThread {
      if (!enabled) {
        permissionRequested = false
        stopVisualizer(emitZero = true)
        invoke.resolve()
        return@runOnUiThread
      }
      if (!paused) {
        ensureRunning()
      }
      invoke.resolve()
    }
  }

  private fun hasAudioPermission(): Boolean {
    return ContextCompat.checkSelfPermission(
      activity,
      Manifest.permission.RECORD_AUDIO,
    ) == PackageManager.PERMISSION_GRANTED
  }

  private fun ensureRunning() {
    if (!wanted || paused) return
    if (!hasAudioPermission()) {
      if (!permissionRequested) {
        permissionRequested = true
        ActivityCompat.requestPermissions(
          activity,
          arrayOf(Manifest.permission.RECORD_AUDIO),
          REQ_RECORD_AUDIO,
        )
      }
      return
    }
    startVisualizer()
  }

  private fun startVisualizer() {
    if (!wanted || paused || visualizer != null) return
    if (!hasAudioPermission()) return
    try {
      val vis = Visualizer(0)
      val range = Visualizer.getCaptureSizeRange()
      // Use 512/1024 samples so low-frequency bins actually fall below 200 Hz at 44.1/48 kHz.
      val size = 512.coerceIn(range[0], range[1])
      vis.captureSize = size
      val maxRate = Visualizer.getMaxCaptureRate()
      val rate = maxRate.coerceAtMost(32_000).coerceAtLeast(1_000)

      lastFrameMs = SystemClock.elapsedRealtime()
      vis.setDataCaptureListener(
        object : Visualizer.OnDataCaptureListener {
          override fun onWaveFormDataCapture(
            visualizer: Visualizer?,
            waveform: ByteArray?,
            samplingRate: Int,
          ) {
            // FFT callback drives all metrics.
          }

          override fun onFftDataCapture(
            visualizer: Visualizer?,
            fft: ByteArray?,
            samplingRate: Int,
          ) {
            if (!wanted || paused || fft == null || fft.size < 4) return
            handleFft(fft, size, samplingRate)
          }
        },
        rate,
        false,
        true,
      )
      vis.enabled = true
      visualizer = vis
    } catch (_: Throwable) {
      stopVisualizer(emitZero = false)
    }
  }

  private fun stopVisualizer(emitZero: Boolean) {
    val vis = visualizer
    visualizer = null
    if (vis != null) {
      try {
        vis.enabled = false
      } catch (_: Throwable) {
      }
      try {
        vis.release()
      } catch (_: Throwable) {
      }
    }
    smoothBass = 0f
    smoothMid = 0f
    smoothHigh = 0f
    smoothLevel = 0f
    beatHold = 0f
    if (emitZero && wasActive) {
      wasActive = false
      dispatchFrame(0f, 0f, 0f, 0f, 0f, false)
    }
  }

  private fun handleFft(fft: ByteArray, captureSize: Int, samplingRateMilliHz: Int) {
    val now = SystemClock.elapsedRealtime()
    val dt = ((now - lastFrameMs).coerceIn(10L, 250L)) / 1000f
    lastFrameMs = now

    val sampleRateHz = (samplingRateMilliHz / 1000f).coerceAtLeast(8_000f)
    val bins = fft.size / 2

    var bassSum = 0f
    var bassCount = 0
    var midSum = 0f
    var midCount = 0
    var highSum = 0f
    var highCount = 0
    var totalSum = 0f

    for (k in 1 until bins) {
      val re = fft[k * 2].toFloat()
      val im = fft[k * 2 + 1].toFloat()
      val mag = hypot(re, im) / 128f
      val freq = k * sampleRateHz / captureSize.toFloat()
      totalSum += mag
      when {
        k <= 2 || freq < 210f -> {
          bassSum += mag
          bassCount++
        }
        freq < 2400f -> {
          midSum += mag
          midCount++
        }
        else -> {
          highSum += mag
          highCount++
        }
      }
    }

    val rawBass = if (bassCount > 0) bassSum / bassCount else 0f
    val rawMid = if (midCount > 0) midSum / midCount else 0f
    val rawHigh = if (highCount > 0) highSum / highCount else 0f
    val rawAll = if (bins > 1) totalSum / (bins - 1) else 0f

    val instantMax = maxOf(rawAll * 1.4f, rawBass * 1.0f)
    if (instantMax > peakEnv) {
      peakEnv += (instantMax - peakEnv) * 0.32f
    } else {
      peakEnv = (peakEnv * exp(-dt * 0.45f)).coerceAtLeast(0.18f)
    }

    fun norm(v: Float, boost: Float): Float {
      return ((v * boost) / peakEnv).coerceIn(0f, 1f).pow(0.8f)
    }

    val silent = rawAll < 0.008f && rawBass < 0.01f
    if (!silent) {
      if (rawBass < bassFloor || bassFloor == 0f) {
        bassFloor += (rawBass - bassFloor) * 0.25f
      } else {
        bassFloor += (rawBass - bassFloor) * 0.015f
      }
      if (rawBass > bassCeil) {
        bassCeil += (rawBass - bassCeil) * 0.45f
      } else {
        bassCeil = (bassCeil * exp(-dt * 0.55f)).coerceAtLeast(bassFloor + 0.04f)
      }
    } else {
      bassFloor *= exp(-dt * 2f)
      bassCeil = (bassCeil * exp(-dt * 0.8f)).coerceAtLeast(0.18f)
    }
    val bassSpan = (bassCeil - bassFloor).coerceAtLeast(0.04f)
    val bassDyn = ((rawBass - bassFloor * 0.82f) / bassSpan).coerceIn(0f, 1f).pow(1.25f)

    val absBass = if (silent) 0f else norm(rawBass, 1.35f)
    val targetBass = if (silent) 0f else maxOf(bassDyn, absBass * 0.72f)
    val targetMid = if (silent) 0f else norm(rawMid, 1.6f)
    val targetHigh = if (silent) 0f else norm(rawHigh, 2.5f)
    val targetLevel = if (silent) 0f else norm(rawAll, 1.45f)

    fun follow(cur: Float, target: Float): Float {
      val k = if (target > cur) 0.82f else 0.34f
      return cur + (target - cur) * k
    }
    smoothBass = follow(smoothBass, targetBass)
    smoothMid = follow(smoothMid, targetMid)
    smoothHigh = follow(smoothHigh, targetHigh)
    smoothLevel = follow(smoothLevel, targetLevel)

    val avgK = if (rawBass > bassAvg) 0.05f else 0.12f
    bassAvg = (bassAvg + (rawBass - bassAvg) * avgK).coerceAtLeast(0.025f)

    val rise = rawBass - prevBass
    val isTransient = rawBass > bassAvg * 1.14f && rise > bassAvg * 0.06f
    val isPunch = bassDyn > 0.78f && rise > bassAvg * 0.04f
    val isBeat = !silent &&
      (now - lastBeatMs) >= 135L &&
      rawBass > 0.03f &&
      (isTransient || isPunch)

    if (isBeat) {
      val ratio = rawBass / bassAvg
      beatHold = maxOf((ratio - 0.85f) * 1.45f, bassDyn).coerceIn(0.65f, 1f)
      lastBeatMs = now
    } else {
      beatHold *= exp(-dt * 7.2f)
      if (beatHold < 0.01f) beatHold = 0f
    }
    prevBass = rawBass

    val active = !silent || smoothLevel > 0.015f || smoothBass > 0.015f || beatHold > 0.02f
    if (!active) {
      smoothBass = 0f
      smoothMid = 0f
      smoothHigh = 0f
      smoothLevel = 0f
      beatHold = 0f
    }

    if ((active || wasActive) && (beatHold > 0.35f || !active || now - lastEmitMs >= 22L)) {
      wasActive = active
      lastEmitMs = now
      dispatchFrame(smoothBass, smoothMid, smoothHigh, smoothLevel, beatHold, active)
    }
  }

  private fun dispatchFrame(
    bass: Float,
    mid: Float,
    high: Float,
    level: Float,
    beat: Float,
    active: Boolean,
  ) {
    val host = activity as? MainActivity ?: return
    val json = String.format(
      Locale.US,
      "{\"bass\":%.3f,\"mid\":%.3f,\"high\":%.3f,\"level\":%.3f,\"beat\":%.3f,\"active\":%b}",
      bass,
      mid,
      high,
      level,
      beat,
      active,
    )
    host.dispatchAudioPulse(json)
  }
}
