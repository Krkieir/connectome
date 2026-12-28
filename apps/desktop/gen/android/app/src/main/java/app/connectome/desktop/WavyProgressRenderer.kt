package app.connectome.desktop

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import kotlin.math.PI
import kotlin.math.sin

/**
 * Renders a Material 3 Expressive-inspired wavy progress bar with stage milestone
 * dots into a compact Bitmap suitable for notification RemoteViews.
 */
internal object WavyProgressRenderer {
  private const val WIDTH = 560
  private const val HEIGHT = 44

  fun render(
    progress: Int,
    max: Int,
    stageWeights: IntArray,
    darkTheme: Boolean,
    phase: Float,
  ): Bitmap {
    val bmp = Bitmap.createBitmap(WIDTH, HEIGHT, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bmp)

    val activeColor = if (darkTheme) Color.parseColor("#FFFFFF") else Color.parseColor("#0F1011")
    val trackColor = if (darkTheme) Color.parseColor("#3D4046") else Color.parseColor("#D0D3D9")
    val haloColor = if (darkTheme) Color.parseColor("#44FFFFFF") else Color.parseColor("#2A0F1011")
    val dotUpcomingFill = if (darkTheme) Color.parseColor("#202226") else Color.parseColor("#F1F2F4")

    val padX = 14f
    val cy = HEIGHT * 0.5f
    val usableW = WIDTH - padX * 2f
    val safeMax = if (max > 0) max else 100
    val frac = (progress.toFloat() / safeMax.toFloat()).coerceIn(0f, 1f)
    val splitX = padX + usableW * frac

    val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.STROKE
      strokeCap = Paint.Cap.ROUND
      strokeWidth = 6f
      color = trackColor
    }

    val wavePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.STROKE
      strokeCap = Paint.Cap.ROUND
      strokeJoin = Paint.Join.ROUND
      strokeWidth = 7f
      color = activeColor
    }

    // Remaining straight track with small gap after the active head dot
    val gapStart = (splitX + 10f).coerceAtMost(padX + usableW)
    if (gapStart < padX + usableW) {
      canvas.drawLine(gapStart, cy, padX + usableW, cy, trackPaint)
    }

    // Active wavy line (sine wave, damped neatly at start and head)
    if (frac > 0.01f) {
      val amplitude = 6.2f
      val wavelength = 36f
      val path = Path()
      val steps = ((splitX - padX) / 2.5f).toInt().coerceAtLeast(2)
      for (i in 0..steps) {
        val t = i.toFloat() / steps.toFloat()
        val x = padX + (splitX - padX) * t
        val edge = (minOf(x - padX, splitX - x) / 14f).coerceIn(0f, 1f)
        val y = cy + sin(((x - padX) / wavelength) * (2f * PI.toFloat()) - phase) * amplitude * edge
        if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
      }
      canvas.drawPath(path, wavePaint)
    }

    // Stage boundary milestone dots
    val totalWeight = stageWeights.sum().takeIf { it > 0 } ?: 100
    val dotFill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    val dotStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.STROKE
      strokeWidth = 3f
      color = trackColor
    }

    var acc = 0
    for (i in 0 until stageWeights.size - 1) {
      acc += stageWeights[i]
      val p = (acc.toFloat() / totalWeight.toFloat()).coerceIn(0f, 1f)
      val dx = padX + usableW * p
      val reached = frac >= p - 0.005f
      if (reached) {
        dotFill.color = activeColor
        canvas.drawCircle(dx, cy, 5.2f, dotFill)
      } else {
        dotFill.color = dotUpcomingFill
        canvas.drawCircle(dx, cy, 5.2f, dotFill)
        canvas.drawCircle(dx, cy, 5.2f, dotStroke)
      }
    }

    // Active glowing tracker dot at the current head
    val haloPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.FILL
      color = haloColor
    }
    canvas.drawCircle(splitX, cy, 12.5f, haloPaint)
    dotFill.color = activeColor
    canvas.drawCircle(splitX, cy, 7f, dotFill)

    return bmp
  }
}
