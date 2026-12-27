package app.connectome.desktop

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@TauriPlugin
class AppUpdatePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun getVersionInfo(invoke: Invoke) {
    try {
      val pm = activity.packageManager
      val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        pm.getPackageInfo(activity.packageName, PackageManager.PackageInfoFlags.of(0))
      } else {
        @Suppress("DEPRECATION")
        pm.getPackageInfo(activity.packageName, 0)
      }
      val versionCode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        info.longVersionCode
      } else {
        @Suppress("DEPRECATION")
        info.versionCode.toLong()
      }
      val res = JSObject()
        .put("versionName", info.versionName ?: "")
        .put("versionCode", versionCode)
      invoke.resolve(res)
    } catch (ex: Exception) {
      invoke.reject("Не удалось получить версию приложения: ${ex.message}", ex)
    }
  }

  @Command
  fun installApk(invoke: Invoke) {
    val rawPath = invoke.getArgs().getString("path", "").orEmpty()
    if (rawPath.isBlank()) {
      invoke.reject("Не указан путь к APK")
      return
    }
    try {
      val updateDir = File(activity.cacheDir, "update").canonicalFile
      val apkFile = File(rawPath).canonicalFile
      if (!apkFile.path.startsWith(updateDir.path + File.separator)) {
        invoke.reject("Недопустимый путь к APK")
        return
      }
      if (!apkFile.isFile || apkFile.length() == 0L) {
        invoke.reject("Файл APK не найден или пуст")
        return
      }
      val uri = FileProvider.getUriForFile(
        activity,
        "${activity.packageName}.fileprovider",
        apkFile,
      )
      val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, "application/vnd.android.package-archive")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      activity.runOnUiThread {
        try {
          activity.startActivity(intent)
          invoke.resolve()
        } catch (ex: Exception) {
          invoke.reject("Не удалось запустить установщик APK: ${ex.message}", ex)
        }
      }
    } catch (ex: Exception) {
      invoke.reject("Ошибка подготовки установки APK: ${ex.message}", ex)
    }
  }

  @Command
  fun openUrl(invoke: Invoke) {
    val rawUrl = invoke.getArgs().getString("url", "").orEmpty()
    val uri = runCatching { Uri.parse(rawUrl) }.getOrNull()
    val scheme = uri?.scheme?.lowercase()
    if (uri == null || (scheme != "https" && scheme != "http")) {
      invoke.reject("Недопустимая ссылка")
      return
    }
    activity.runOnUiThread {
      try {
        val intent = Intent(Intent.ACTION_VIEW, uri)
          .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity.startActivity(intent)
        invoke.resolve()
      } catch (ex: Exception) {
        invoke.reject("Не удалось открыть ссылку: ${ex.message}", ex)
      }
    }
  }
}
