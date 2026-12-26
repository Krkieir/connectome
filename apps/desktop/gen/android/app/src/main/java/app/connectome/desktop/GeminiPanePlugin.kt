package app.connectome.desktop

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Region
import android.net.Uri
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.core.view.WindowCompat
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONArray
import java.util.ArrayDeque

internal fun sanitizeWebViewUserAgent(raw: String): String {
  // Google Sign-In often rejects WebView UAs containing "; wv" (403 disallowed_useragent).
  return raw
    .replace("; wv", "")
    .replace(Regex("Version/\\d+\\.\\d+\\s+"), "")
    .replace(Regex("\\s{2,}"), " ")
    .trim()
}

private class ClippedPaneLayout(context: Context) : FrameLayout(context) {
  private var clipPath: Path? = null
  private var hitRegion: Region? = null
  private var lastKey: String? = null

  fun setClipShape(shapeFull: Boolean, boxes: List<ShapeRect>, holes: List<ShapeRect>) {
    if (shapeFull && holes.isEmpty()) {
      if (clipPath == null && hitRegion == null && lastKey == "full") return
      clipPath = null
      hitRegion = null
      lastKey = "full"
      invalidate()
      return
    }

    val w = width.coerceAtLeast(1)
    val h = height.coerceAtLeast(1)
    val key = "${w}x${h}|$shapeFull|$boxes|$holes"
    if (key == lastKey) return
    lastKey = key
    val boundsRegion = Region(0, 0, w, h)

    val combinedPath = Path()
    if (shapeFull) {
      combinedPath.addRect(0f, 0f, w.toFloat(), h.toFloat(), Path.Direction.CW)
    } else {
      for (b in boxes) {
        val part = Path()
        val rect = RectF(b.left.toFloat(), b.top.toFloat(), b.right.toFloat(), b.bottom.toFloat())
        val r = b.radius.coerceAtLeast(0).toFloat()
        part.addRoundRect(rect, r, r, Path.Direction.CW)
        combinedPath.op(part, Path.Op.UNION)
      }
    }

    for (hole in holes) {
      val part = Path()
      val rect = RectF(
        hole.left.toFloat(),
        hole.top.toFloat(),
        hole.right.toFloat(),
        hole.bottom.toFloat(),
      )
      val r = hole.radius.coerceAtLeast(0).toFloat()
      part.addRoundRect(rect, r, r, Path.Direction.CW)
      combinedPath.op(part, Path.Op.DIFFERENCE)
    }

    val region = Region()
    region.setPath(combinedPath, boundsRegion)
    clipPath = combinedPath
    hitRegion = region
    invalidate()
  }

  override fun dispatchDraw(canvas: Canvas) {
    val path = clipPath
    if (path != null) {
      val save = canvas.save()
      canvas.clipPath(path)
      super.dispatchDraw(canvas)
      canvas.restoreToCount(save)
    } else {
      super.dispatchDraw(canvas)
    }
  }

  override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
    val region = hitRegion
    if (region != null && !region.contains(ev.x.toInt(), ev.y.toInt())) {
      // Let touches outside the clipped Gemini shape pass through to HomePage.tsx / menus.
      return false
    }
    return super.dispatchTouchEvent(ev)
  }
}

private data class ShapeRect(
  val left: Int,
  val top: Int,
  val right: Int,
  val bottom: Int,
  val radius: Int,
)

@TauriPlugin
class GeminiPanePlugin(private val activity: Activity) : Plugin(activity) {
  private var container: ClippedPaneLayout? = null
  private var webView: WebView? = null
  private var cookieManager: CookieManager? = null
  private var currentProfile: String? = null
  private var currentLabel: String? = null

  private var shapeFull: Boolean = true
  private var shapeBoxes: List<ShapeRect> = emptyList()
  private var holes: List<ShapeRect> = emptyList()

  private var fallbackScripts: List<String> = emptyList()

  private val eventLock = Any()
  private val eventQueue = ArrayDeque<JSObject>()
  private var waitingInvoke: Invoke? = null

  private fun emitEvent(obj: JSObject) {
    val pending: Invoke?
    synchronized(eventLock) {
      pending = waitingInvoke
      if (pending != null) {
        waitingInvoke = null
      } else {
        if (eventQueue.size >= 64) eventQueue.removeFirst()
        eventQueue.addLast(obj)
      }
    }
    pending?.resolve(obj)
  }

  private fun parseRects(arr: JSONArray?): List<ShapeRect> {
    if (arr == null) return emptyList()
    val out = ArrayList<ShapeRect>(arr.length())
    for (i in 0 until arr.length()) {
      val o = arr.optJSONObject(i) ?: continue
      out.add(
        ShapeRect(
          left = o.optInt("left", 0),
          top = o.optInt("top", 0),
          right = o.optInt("right", 0),
          bottom = o.optInt("bottom", 0),
          radius = o.optInt("radius", 0),
        ),
      )
    }
    return out
  }

  @SuppressLint("SetJavaScriptEnabled")
  @Command
  fun open(invoke: Invoke) {
    val args = invoke.getArgs()
    val label = args.getString("label", "").orEmpty()
    val profileName = args.getString("profileName", "google_acc_1").orEmpty().ifBlank { "google_acc_1" }
    val url = args.getString("url", "https://gemini.google.com/app").orEmpty()
    val light = args.getBoolean("light", false)
    val skinScript = args.getString("skinScript", "").orEmpty()
    val frameScript = args.getString("frameScript", "").orEmpty()
    val x = args.getInteger("x", 0)
    val y = args.getInteger("y", 0)
    val w = args.getInteger("width", 1).coerceAtLeast(1)
    val h = args.getInteger("height", 1).coerceAtLeast(1)

    if (!url.startsWith("https://") && !url.startsWith("http://")) {
      invoke.reject("Invalid URL scheme")
      return
    }

    activity.runOnUiThread {
      try {
        closeInternal()

        val root = activity.findViewById<ViewGroup>(android.R.id.content)
        val paneContainer = ClippedPaneLayout(activity).apply {
          visibility = View.GONE
          setBackgroundColor(Color.TRANSPARENT)
        }

        val wv = WebView(activity)
        // `setProfile` must be called before any other method on the WebView instance.
        val cm = if (WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
          WebViewCompat.setProfile(wv, profileName)
          ProfileStore.getInstance().getOrCreateProfile(profileName).cookieManager
        } else {
          CookieManager.getInstance()
        }
        cm.setAcceptCookie(true)
        cm.setAcceptThirdPartyCookies(wv, true)
        wv.setBackgroundColor(if (light) Color.rgb(250, 250, 250) else Color.rgb(15, 16, 17))

        // Untrusted page: never call addJavascriptInterface.
        wv.settings.apply {
          javaScriptEnabled = true
          domStorageEnabled = true
          allowFileAccess = false
          allowContentAccess = false
          javaScriptCanOpenWindowsAutomatically = true
          setSupportMultipleWindows(false)
          useWideViewPort = true
          loadWithOverviewMode = true
          userAgentString = sanitizeWebViewUserAgent(userAgentString)
        }

        val scripts = listOf(skinScript, frameScript).filter { it.isNotEmpty() }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
          fallbackScripts = emptyList()
          val origins = setOf("https://gemini.google.com")
          for (s in scripts) {
            WebViewCompat.addDocumentStartJavaScript(wv, s, origins)
          }
        } else {
          fallbackScripts = scripts
        }

        wv.webChromeClient = object : WebChromeClient() {
          override fun onReceivedTitle(view: WebView?, title: String?) {
            if (currentLabel != label || title.isNullOrEmpty()) return
            if (title.startsWith("ct-shape ")) {
              emitEvent(
                JSObject()
                  .put("kind", "title")
                  .put("label", label)
                  .put("title", title)
                  .put("url", view?.url.orEmpty()),
              )
            }
          }
        }

        wv.webViewClient = object : WebViewClient() {
          override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
            val scheme = request?.url?.scheme?.lowercase() ?: return true
            return scheme != "https" && scheme != "http"
          }

          override fun onPageStarted(view: WebView?, pageUrl: String?, favicon: android.graphics.Bitmap?) {
            if (currentLabel != label) return
            emitEvent(
              JSObject()
                .put("kind", "page_started")
                .put("label", label)
                .put("url", pageUrl.orEmpty()),
            )
          }

          override fun onPageFinished(view: WebView?, pageUrl: String?) {
            if (currentLabel != label) return
            if (fallbackScripts.isNotEmpty() && view != null && pageUrl != null) {
              val host = Uri.parse(pageUrl).host
              if (host.equals("gemini.google.com", ignoreCase = true)) {
                for (s in fallbackScripts) {
                  view.evaluateJavascript(s, null)
                }
              }
            }
            cookieManager?.flush()
            emitEvent(
              JSObject()
                .put("kind", "page_finished")
                .put("label", label)
                .put("url", pageUrl.orEmpty()),
            )
          }

          override fun doUpdateVisitedHistory(view: WebView?, pageUrl: String?, isReload: Boolean) {
            super.doUpdateVisitedHistory(view, pageUrl, isReload)
            if (currentLabel != label) return
            emitEvent(
              JSObject()
                .put("kind", "url_changed")
                .put("label", label)
                .put("url", pageUrl.orEmpty()),
            )
          }
        }

        paneContainer.addView(
          wv,
          FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.MATCH_PARENT,
          ),
        )
        val lp = FrameLayout.LayoutParams(w, h).apply {
          leftMargin = x
          topMargin = y
        }
        root.addView(paneContainer, lp)

        container = paneContainer
        webView = wv
        cookieManager = cm
        currentProfile = profileName
        currentLabel = label
        shapeFull = true
        shapeBoxes = emptyList()
        holes = emptyList()

        wv.loadUrl(url)
        invoke.resolve()
      } catch (ex: Exception) {
        closeInternal()
        invoke.reject("Не удалось открыть панель Gemini: ${ex.message}", ex)
      }
    }
  }

  @Command
  fun navigate(invoke: Invoke) {
    val url = invoke.getArgs().getString("url", "").orEmpty()
    if (!url.startsWith("https://") && !url.startsWith("http://")) {
      invoke.reject("Invalid URL scheme")
      return
    }
    activity.runOnUiThread {
      webView?.loadUrl(url)
      invoke.resolve()
    }
  }

  @Command
  fun setBounds(invoke: Invoke) {
    val args = invoke.getArgs()
    val x = args.getInteger("x", 0)
    val y = args.getInteger("y", 0)
    val w = args.getInteger("width", 1).coerceAtLeast(1)
    val h = args.getInteger("height", 1).coerceAtLeast(1)
    activity.runOnUiThread {
      container?.let { c ->
        val lp = (c.layoutParams as? FrameLayout.LayoutParams) ?: FrameLayout.LayoutParams(w, h)
        if (lp.width != w || lp.height != h || lp.leftMargin != x || lp.topMargin != y) {
          lp.width = w
          lp.height = h
          lp.leftMargin = x
          lp.topMargin = y
          c.layoutParams = lp
          c.post { c.setClipShape(shapeFull, shapeBoxes, holes) }
        }
      }
      invoke.resolve()
    }
  }

  @Command
  fun setVisible(invoke: Invoke) {
    val visible = invoke.getArgs().getBoolean("visible", false)
    activity.runOnUiThread {
      container?.let { c ->
        c.visibility = if (visible) View.VISIBLE else View.GONE
        if (visible) {
          c.setClipShape(shapeFull, shapeBoxes, holes)
          c.bringToFront()
        } else {
          webView?.clearFocus()
        }
      }
      invoke.resolve()
    }
  }

  @Command
  fun setClip(invoke: Invoke) {
    val args = invoke.getArgs()
    val full = args.getBoolean("full", true)
    val boxes = parseRects(args.optJSONArray("boxes"))
    val holeList = parseRects(args.optJSONArray("holes"))
    activity.runOnUiThread {
      shapeFull = full
      shapeBoxes = boxes
      holes = holeList
      container?.setClipShape(full, boxes, holeList)
      invoke.resolve()
    }
  }

  @Command
  fun setViewOptions(invoke: Invoke) {
    val args = invoke.getArgs()
    val original = args.getBoolean("original", false)
    val nav = args.getBoolean("showNav", false)
    val js = "document.documentElement.toggleAttribute('data-connectome-original', $original);" +
      "document.documentElement.toggleAttribute('data-connectome-nav', $nav);"
    activity.runOnUiThread {
      webView?.evaluateJavascript(js, null)
      invoke.resolve()
    }
  }

  @Command
  fun setTheme(invoke: Invoke) {
    val light = invoke.getArgs().getBoolean("light", false)
    activity.runOnUiThread {
      try {
        val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        controller.isAppearanceLightStatusBars = light
        controller.isAppearanceLightNavigationBars = light
        webView?.setBackgroundColor(if (light) Color.rgb(250, 250, 250) else Color.rgb(15, 16, 17))
      } catch (_: Exception) {
      }
      invoke.resolve()
    }
  }

  @Command
  fun getState(invoke: Invoke) {
    val args = invoke.getArgs()
    val includeCookies = args.getBoolean("includeCookies", true)
    val flushCookies = args.getBoolean("flushCookies", false)
    activity.runOnUiThread {
      val cm = cookieManager
      val cookiesObj = JSObject()
      if (includeCookies && cm != null) {
        if (flushCookies) {
          cm.flush()
        }
        for (u in listOf("https://gemini.google.com", "https://google.com")) {
          val raw = cm.getCookie(u)
          if (!raw.isNullOrBlank()) {
            cookiesObj.put(u, raw)
          }
        }
      }
      invoke.resolve(
        JSObject()
          .put("url", webView?.url.orEmpty())
          .put("label", currentLabel.orEmpty())
          .put("cookies", cookiesObj),
      )
    }
  }

  @Command
  fun nextEvent(invoke: Invoke) {
    val immediate: JSObject?
    val previous: Invoke?
    synchronized(eventLock) {
      immediate = if (eventQueue.isNotEmpty()) eventQueue.removeFirst() else null
      if (immediate != null) {
        previous = null
      } else {
        previous = waitingInvoke
        waitingInvoke = invoke
      }
    }
    previous?.resolve(JSObject().put("kind", "cancelled"))
    if (immediate != null) {
      invoke.resolve(immediate)
    }
  }

  @Command
  fun close(invoke: Invoke) {
    activity.runOnUiThread {
      closeInternal()
      invoke.resolve()
    }
  }

  private fun closeInternal() {
    currentLabel = null
    currentProfile = null
    cookieManager = null
    fallbackScripts = emptyList()
    webView?.let { w ->
      w.stopLoading()
      (w.parent as? ViewGroup)?.removeView(w)
      w.destroy()
    }
    webView = null
    container?.let { c ->
      (c.parent as? ViewGroup)?.removeView(c)
    }
    container = null
    emitEvent(JSObject().put("kind", "closed"))
  }

  override fun onDestroy() {
    activity.runOnUiThread { closeInternal() }
    super.onDestroy()
  }
}
