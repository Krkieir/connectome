package app.connectome.desktop

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

class LoginWebViewActivity : AppCompatActivity() {

  companion object {
    const val EXTRA_REQUEST_ID = "request_id"
    const val EXTRA_PROFILE_NAME = "profile_name"
    const val EXTRA_TITLE = "title"
    const val EXTRA_START_URL = "start_url"
    const val EXTRA_COOKIE_URLS = "cookie_urls"
    const val EXTRA_JS_EVAL_HOST = "js_eval_host"
    const val EXTRA_JS_EVAL_SCRIPT = "js_eval_script"
    const val EXTRA_AUTO_FINISH_URL = "auto_finish_url"
    const val EXTRA_AUTO_FINISH_COOKIE = "auto_finish_cookie"
    const val EXTRA_RESULT_ID = "result_id"

    private const val EVAL_TIMEOUT_MS = 2500L
  }

  private var webView: WebView? = null
  private var cookieManager: CookieManager? = null
  private var subtitleView: TextView? = null
  private var progressBar: ProgressBar? = null

  private var requestId: String = ""
  private var cookieUrls: List<String> = emptyList()
  private var jsEvalHost: String? = null
  private var jsEvalScript: String? = null
  private var autoFinishUrl: String? = null
  private var autoFinishCookie: String? = null

  private val finishing = AtomicBoolean(false)
  private val handler = Handler(Looper.getMainLooper())

  @SuppressLint("SetJavaScriptEnabled")
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    requestId = intent.getStringExtra(EXTRA_REQUEST_ID).orEmpty()
    val profileName = intent.getStringExtra(EXTRA_PROFILE_NAME).orEmpty().ifBlank { "default" }
    val titleText = intent.getStringExtra(EXTRA_TITLE).orEmpty().ifBlank { "Вход" }
    val startUrl = intent.getStringExtra(EXTRA_START_URL).orEmpty()
    cookieUrls = intent.getStringArrayListExtra(EXTRA_COOKIE_URLS) ?: listOf(startUrl)
    jsEvalHost = intent.getStringExtra(EXTRA_JS_EVAL_HOST)?.takeIf { it.isNotBlank() }
    jsEvalScript = intent.getStringExtra(EXTRA_JS_EVAL_SCRIPT)?.takeIf { it.isNotBlank() }
    autoFinishUrl = intent.getStringExtra(EXTRA_AUTO_FINISH_URL)?.takeIf { it.isNotBlank() }
    autoFinishCookie = intent.getStringExtra(EXTRA_AUTO_FINISH_COOKIE)?.takeIf { it.isNotBlank() }

    if (startUrl.isBlank() || (!startUrl.startsWith("https://") && !startUrl.startsWith("http://"))) {
      storeAndFinish(cancelled = true, evalResult = null)
      return
    }

    val isDark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
      Configuration.UI_MODE_NIGHT_YES
    val bgColor = if (isDark) Color.parseColor("#131314") else Color.parseColor("#FFFFFF")
    val barColor = if (isDark) Color.parseColor("#1B1C1E") else Color.parseColor("#F5F6F8")
    val borderColor = if (isDark) Color.parseColor("#2E3034") else Color.parseColor("#E0E2E7")
    val fgColor = if (isDark) Color.parseColor("#E8EAED") else Color.parseColor("#1F1F1F")
    val mutedColor = if (isDark) Color.parseColor("#9AA0A6") else Color.parseColor("#5F6368")
    val accentBg = if (isDark) Color.parseColor("#E8EAED") else Color.parseColor("#1F1F1F")
    val accentFg = if (isDark) Color.parseColor("#131314") else Color.parseColor("#FFFFFF")

    val root = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setBackgroundColor(bgColor)
      layoutParams = ViewGroup.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.MATCH_PARENT,
      )
    }

    val topBarContainer = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setBackgroundColor(barColor)
    }

    val topBar = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setPadding(dp(6), dp(6), dp(10), dp(6))
      minimumHeight = dp(52)
    }

    val closeBtn = TextView(this).apply {
      text = "✕"
      setTextColor(fgColor)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
      gravity = Gravity.CENTER
      val size = dp(40)
      layoutParams = LinearLayout.LayoutParams(size, size)
      isClickable = true
      isFocusable = true
      contentDescription = "Закрыть"
      setOnClickListener { captureAndFinish(cancelled = false) }
    }

    val titleCol = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
        marginStart = dp(4)
        marginEnd = dp(8)
      }
    }

    val titleView = TextView(this).apply {
      text = titleText
      setTextColor(fgColor)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
      setTypeface(null, Typeface.BOLD)
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
    }

    subtitleView = TextView(this).apply {
      text = Uri.parse(startUrl).host.orEmpty()
      setTextColor(mutedColor)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
    }

    titleCol.addView(titleView)
    titleCol.addView(subtitleView)

    val reloadBtn = TextView(this).apply {
      text = "↻"
      setTextColor(fgColor)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
      gravity = Gravity.CENTER
      val size = dp(40)
      layoutParams = LinearLayout.LayoutParams(size, size)
      isClickable = true
      isFocusable = true
      contentDescription = "Обновить"
      setOnClickListener { webView?.reload() }
    }

    val doneBtn = TextView(this).apply {
      text = "Готово"
      setTextColor(accentFg)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(dp(14), dp(8), dp(14), dp(8))
      background = GradientDrawable().apply {
        setColor(accentBg)
        cornerRadius = dp(18).toFloat()
      }
      layoutParams = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
      ).apply {
        marginStart = dp(4)
      }
      isClickable = true
      isFocusable = true
      setOnClickListener { captureAndFinish(cancelled = false) }
    }

    topBar.addView(closeBtn)
    topBar.addView(titleCol)
    topBar.addView(reloadBtn)
    topBar.addView(doneBtn)

    val divider = View(this).apply {
      setBackgroundColor(borderColor)
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1))
    }

    topBarContainer.addView(topBar)
    topBarContainer.addView(divider)

    progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
      max = 100
      progress = 0
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(2))
      visibility = View.GONE
    }

    val webContainer = FrameLayout(this).apply {
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
    }

    val wv = WebView(this)
    // `setProfile` must run before any other method on the WebView instance.
    val cm = if (WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
      WebViewCompat.setProfile(wv, profileName)
      ProfileStore.getInstance().getOrCreateProfile(profileName).cookieManager
    } else {
      CookieManager.getInstance()
    }
    cm.setAcceptCookie(true)
    cm.setAcceptThirdPartyCookies(wv, true)
    cookieManager = cm

    wv.layoutParams = FrameLayout.LayoutParams(
      FrameLayout.LayoutParams.MATCH_PARENT,
      FrameLayout.LayoutParams.MATCH_PARENT,
    )
    // No addJavascriptInterface: external login pages remain completely untrusted.
    wv.settings.apply {
      javaScriptEnabled = true
      domStorageEnabled = true
      allowFileAccess = false
      allowContentAccess = false
      javaScriptCanOpenWindowsAutomatically = true
      setSupportMultipleWindows(false)
      useWideViewPort = true
      loadWithOverviewMode = true
      userAgentString = sanitizeUserAgent(userAgentString)
    }

    wv.webChromeClient = object : WebChromeClient() {
      override fun onProgressChanged(view: WebView?, newProgress: Int) {
        progressBar?.let { pb ->
          if (newProgress in 1..99) {
            pb.visibility = View.VISIBLE
            pb.progress = newProgress
          } else {
            pb.visibility = View.GONE
          }
        }
      }
    }

    wv.webViewClient = object : WebViewClient() {
      override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
        val scheme = request?.url?.scheme?.lowercase() ?: return true
        return scheme != "https" && scheme != "http"
      }

      override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
        super.doUpdateVisitedHistory(view, url, isReload)
        updateHost(url)
        maybeAutoFinish()
      }

      override fun onPageFinished(view: WebView?, url: String?) {
        super.onPageFinished(view, url)
        updateHost(url)
        cookieManager?.flush()
        maybeAutoFinish()
      }
    }

    webView = wv
    webContainer.addView(wv)

    root.addView(topBarContainer)
    root.addView(progressBar)
    root.addView(webContainer)

    ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      topBarContainer.setPadding(bars.left, bars.top, bars.right, 0)
      webContainer.setPadding(bars.left, 0, bars.right, maxOf(bars.bottom, ime.bottom))
      insets
    }

    setContentView(root)

    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val w = webView
        if (w != null && w.canGoBack()) {
          w.goBack()
        } else {
          captureAndFinish(cancelled = false)
        }
      }
    })

    wv.loadUrl(startUrl)
  }

  private fun sanitizeUserAgent(raw: String): String {
    // Google Sign-In often rejects WebView UAs containing "; wv" (403 disallowed_useragent).
    return raw
      .replace("; wv", "")
      .replace(Regex("Version/\\d+\\.\\d+\\s+"), "")
      .replace(Regex("\\s{2,}"), " ")
      .trim()
  }

  private fun updateHost(url: String?) {
    if (url.isNullOrBlank()) return
    val host = Uri.parse(url).host
    if (!host.isNullOrBlank()) {
      subtitleView?.text = host
    }
  }

  private fun maybeAutoFinish() {
    val targetUrl = autoFinishUrl ?: return
    val requiredCookie = autoFinishCookie ?: return
    if (finishing.get()) return
    val raw = cookieManager?.getCookie(targetUrl).orEmpty()
    val found = raw.split(';')
      .map { it.trim() }
      .any { it.startsWith("$requiredCookie=") }
    if (found) {
      captureAndFinish(cancelled = false)
    }
  }

  private fun captureAndFinish(cancelled: Boolean) {
    if (!finishing.compareAndSet(false, true)) return
    cookieManager?.flush()

    val w = webView
    val script = jsEvalScript
    val host = jsEvalHost
    val currentHost = w?.url?.let { Uri.parse(it).host }

    if (!cancelled && w != null && script != null && (host == null || currentHost.equals(host, ignoreCase = true))) {
      val completed = AtomicBoolean(false)
      val timeout = Runnable {
        if (completed.compareAndSet(false, true)) {
          storeAndFinish(cancelled = false, evalResult = null)
        }
      }
      handler.postDelayed(timeout, EVAL_TIMEOUT_MS)
      w.evaluateJavascript(script) { rawResult ->
        if (completed.compareAndSet(false, true)) {
          handler.removeCallbacks(timeout)
          val cleaned = rawResult?.takeIf { it != "null" }
          storeAndFinish(cancelled = false, evalResult = cleaned)
        }
      }
    } else {
      storeAndFinish(cancelled = cancelled, evalResult = null)
    }
  }

  private fun storeAndFinish(cancelled: Boolean, evalResult: String?) {
    val cookiesObj = JSONObject()
    val cm = cookieManager
    if (cm != null) {
      for (u in cookieUrls) {
        val value = cm.getCookie(u)
        if (!value.isNullOrBlank()) {
          cookiesObj.put(u, value)
        }
      }
    }

    val payload = JSONObject()
      .put("cookies", cookiesObj)
      .put("evalResult", evalResult ?: JSONObject.NULL)
      .put("cancelled", cancelled)

    if (requestId.isNotEmpty()) {
      LoginResultStore.put(requestId, payload.toString())
    }

    val data = Intent().putExtra(EXTRA_RESULT_ID, requestId)
    setResult(if (cancelled) Activity.RESULT_CANCELED else Activity.RESULT_OK, data)
    finish()
  }

  override fun onDestroy() {
    handler.removeCallbacksAndMessages(null)
    webView?.let { w ->
      w.stopLoading()
      (w.parent as? ViewGroup)?.removeView(w)
      w.destroy()
    }
    webView = null
    super.onDestroy()
  }

  private fun dp(value: Int): Int {
    return TypedValue.applyDimension(
      TypedValue.COMPLEX_UNIT_DIP,
      value.toFloat(),
      resources.displayMetrics,
    ).toInt()
  }
}
