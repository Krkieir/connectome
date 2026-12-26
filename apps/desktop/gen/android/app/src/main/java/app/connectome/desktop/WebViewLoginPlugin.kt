package app.connectome.desktop

import android.app.Activity
import android.content.Intent
import android.webkit.CookieManager
import android.webkit.WebStorage
import androidx.activity.result.ActivityResult
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewFeature
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

internal object LoginResultStore {
  private val results = ConcurrentHashMap<String, String>()

  fun put(id: String, json: String) {
    results[id] = json
  }

  fun take(id: String): String? = results.remove(id)
}

@TauriPlugin
class WebViewLoginPlugin(private val activity: Activity) : Plugin(activity) {
  private val inFlight = AtomicBoolean(false)

  @Command
  fun openLogin(invoke: Invoke) {
    val args = invoke.getArgs()
    val startUrl = args.getString("startUrl", "").orEmpty()
    if (startUrl.isBlank()) {
      invoke.reject("Missing startUrl")
      return
    }
    if (!inFlight.compareAndSet(false, true)) {
      invoke.reject("Окно входа уже открыто")
      return
    }

    val requestId = UUID.randomUUID().toString()
    val cookieUrls = ArrayList<String>()
    val arr = args.optJSONArray("cookieUrls")
    if (arr != null) {
      for (i in 0 until arr.length()) {
        val u = arr.optString(i)
        if (!u.isNullOrBlank()) cookieUrls.add(u)
      }
    }
    if (cookieUrls.isEmpty()) {
      cookieUrls.add(startUrl)
    }

    val intent = Intent(activity, LoginWebViewActivity::class.java).apply {
      putExtra(LoginWebViewActivity.EXTRA_REQUEST_ID, requestId)
      putExtra(LoginWebViewActivity.EXTRA_PROFILE_NAME, args.getString("profileName", "default"))
      putExtra(LoginWebViewActivity.EXTRA_TITLE, args.getString("title", "Вход"))
      putExtra(LoginWebViewActivity.EXTRA_START_URL, startUrl)
      putStringArrayListExtra(LoginWebViewActivity.EXTRA_COOKIE_URLS, cookieUrls)
      args.getString("jsEvalHost", null)?.let {
        putExtra(LoginWebViewActivity.EXTRA_JS_EVAL_HOST, it)
      }
      args.getString("jsEvalScript", null)?.let {
        putExtra(LoginWebViewActivity.EXTRA_JS_EVAL_SCRIPT, it)
      }
      args.getString("autoFinishUrl", null)?.let {
        putExtra(LoginWebViewActivity.EXTRA_AUTO_FINISH_URL, it)
      }
      args.getString("autoFinishCookie", null)?.let {
        putExtra(LoginWebViewActivity.EXTRA_AUTO_FINISH_COOKIE, it)
      }
    }

    activity.runOnUiThread {
      try {
        startActivityForResult(invoke, intent, "onLoginResult")
      } catch (ex: Exception) {
        inFlight.set(false)
        invoke.reject("Не удалось открыть окно входа: ${ex.message}", ex)
      }
    }
  }

  @ActivityCallback
  fun onLoginResult(invoke: Invoke, result: ActivityResult) {
    inFlight.set(false)
    val resultId = result.data?.getStringExtra(LoginWebViewActivity.EXTRA_RESULT_ID)
    val raw = if (!resultId.isNullOrEmpty()) LoginResultStore.take(resultId) else null
    if (raw != null) {
      try {
        invoke.resolve(JSObject(raw))
        return
      } catch (ex: Exception) {
        invoke.reject("Не удалось обработать ответ окна входа: ${ex.message}", ex)
        return
      }
    }
    val empty = JSObject()
      .put("cookies", JSObject())
      .put("cancelled", result.resultCode != Activity.RESULT_OK)
    invoke.resolve(empty)
  }

  @Command
  fun clearProfile(invoke: Invoke) {
    val profileName = invoke.getArgs().getString("profileName", "").orEmpty()
    activity.runOnUiThread {
      try {
        if (profileName.isNotBlank() && WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
          val store = ProfileStore.getInstance()
          if (store.allProfileNames.contains(profileName)) {
            val profile = store.getProfile(profileName)
            if (profile != null) {
              profile.cookieManager.removeAllCookies(null)
              profile.cookieManager.flush()
              profile.webStorage.deleteAllData()
            }
          }
        } else {
          val cm = CookieManager.getInstance()
          cm.removeAllCookies(null)
          cm.flush()
          WebStorage.getInstance().deleteAllData()
        }
        invoke.resolve()
      } catch (ex: Exception) {
        invoke.reject("Не удалось очистить профиль WebView: ${ex.message}", ex)
      }
    }
  }
}
