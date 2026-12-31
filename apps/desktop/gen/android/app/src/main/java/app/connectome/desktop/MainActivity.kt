package app.connectome.desktop

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : TauriActivity() {
  private var mainWebView: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    requestNotificationPermissionIfNeeded()

    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val wv = mainWebView
        if (wv == null) {
          moveTaskToBack(true)
          return
        }
        val script =
          "(function(){try{return window.__connectomeHandleBack?window.__connectomeHandleBack()===true:false}catch(e){return false}})()"
        wv.evaluateJavascript(script) { result ->
          if (result != "true") {
            // Root Home screen with nothing open: send to background instead of killing the process.
            moveTaskToBack(true)
          }
        }
      }
    })
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    mainWebView = webView
  }

  override fun onPause() {
    AudioPulsePlugin.onHostPause()
    super.onPause()
  }

  override fun onResume() {
    super.onResume()
    AudioPulsePlugin.onHostResume()
  }

  override fun onDestroy() {
    AudioPulsePlugin.onHostDestroy()
    super.onDestroy()
  }

  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == AudioPulsePlugin.REQ_RECORD_AUDIO) {
      val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
      AudioPulsePlugin.onPermissionResult(granted)
    }
  }

  fun dispatchAudioPulse(json: String) {
    val wv = mainWebView ?: return
    val js = "window.dispatchEvent(new CustomEvent('connectome-audio-pulse',{detail:$json}))"
    wv.post { wv.evaluateJavascript(js, null) }
  }

  private fun requestNotificationPermissionIfNeeded() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val granted = ContextCompat.checkSelfPermission(
      this,
      Manifest.permission.POST_NOTIFICATIONS,
    ) == PackageManager.PERMISSION_GRANTED
    if (!granted) {
      ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4200)
    }
  }
}
