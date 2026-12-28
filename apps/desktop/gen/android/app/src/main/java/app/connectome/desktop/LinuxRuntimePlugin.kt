package app.connectome.desktop

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.system.Os
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.BufferedInputStream
import java.io.BufferedReader
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStreamReader
import java.lang.ref.WeakReference
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicInteger
import java.util.zip.ZipInputStream

internal object BionicRuntimePaths {
  const val BOOTSTRAP_URL =
    "https://github.com/termux/termux-packages/releases/download/bootstrap-2026.12.27-r1%2Bapt.android-7/bootstrap-aarch64.zip"
  const val BOOTSTRAP_SHA256 = "92cdf1e22687cf116b5d8faac6748c47afc3ebd29ec3d7e8c7502a107aa46554"
  const val TERMUX_PREFIX = "/data/data/com.termux/files/usr"
  const val TERMUX_HOME = "/data/data/com.termux/files/home"
  const val TERMUX_PREFIX_USER0 = "/data/user/0/com.termux/files/usr"
  const val TERMUX_HOME_USER0 = "/data/user/0/com.termux/files/home"
  const val BIONIC_MARKER = ".connectome-bionic-v1"
  const val NODE_MARKER = ".connectome-node-v1"

  fun hostFilesDir(ctx: Context): File = ctx.filesDir
  fun prefixDir(ctx: Context): File = File(ctx.filesDir, "usr")
  fun homeDir(ctx: Context): File = File(ctx.filesDir, "home").apply { mkdirs() }
  fun tmpDir(ctx: Context): File = File(prefixDir(ctx), "tmp").apply { mkdirs() }

  fun isBionicReady(ctx: Context): Boolean = File(prefixDir(ctx), BIONIC_MARKER).isFile
  fun isNodeReady(ctx: Context): Boolean =
    File(prefixDir(ctx), NODE_MARKER).isFile && File(prefixDir(ctx), "bin/node").exists()

  fun guestPath(ctx: Context): String {
    val prefix = prefixDir(ctx).absolutePath
    val home = homeDir(ctx).absolutePath
    return "$prefix/bin:$home/.local/bin:$home/.npm-global/bin:$home/.opencode/bin:/system/bin"
  }

  fun configureBionicEnv(ctx: Context, pb: ProcessBuilder, extraEnv: Map<String, String>) {
    val prefix = prefixDir(ctx)
    val home = homeDir(ctx)
    val tmp = tmpDir(ctx)
    val certPem = File(prefix, "etc/tls/cert.pem").absolutePath
    val opensslCnf = File(prefix, "etc/tls/openssl.cnf")
    val sh = File(prefix, "bin/sh").absolutePath

    val env = pb.environment()
    env.clear()
    env["PREFIX"] = prefix.absolutePath
    env["HOME"] = home.absolutePath
    env["TMPDIR"] = tmp.absolutePath
    env["TERM"] = "xterm-256color"
    env["LANG"] = "C.UTF-8"
    env["LC_ALL"] = "C.UTF-8"
    env["LD_LIBRARY_PATH"] = File(prefix, "lib").absolutePath
    env["PATH"] = guestPath(ctx)
    env["SHELL"] = sh
    env["SSL_CERT_FILE"] = certPem
    env["CURL_CA_BUNDLE"] = certPem
    env["GIT_SSL_CAINFO"] = certPem
    env["NODE_EXTRA_CA_CERTS"] = certPem
    env["GIT_EXEC_PATH"] = File(prefix, "libexec/git-core").absolutePath
    env["GIT_TEMPLATE_DIR"] = File(prefix, "share/git-core/templates").absolutePath
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["npm_config_prefix"] = prefix.absolutePath
    env["npm_config_script_shell"] = sh
    env["npm_config_cache"] = File(home, ".npm").absolutePath
    env["npm_config_cafile"] = certPem
    if (opensslCnf.isFile) {
      env["OPENSSL_CONF"] = opensslCnf.absolutePath
    }
    for ((k, v) in extraEnv) {
      if (k.isNotBlank() && !k.uppercase().startsWith("CONNECTOME_")) {
        env[k] = v
      }
    }
  }

  fun downloadAndExtractBootstrap(ctx: Context, onLog: (String) -> Unit) {
    val prefix = prefixDir(ctx)
    val home = homeDir(ctx)
    if (isBionicReady(ctx)) {
      ensureRuntimeDirs(prefix, home)
      return
    }
    if (prefix.exists()) {
      onLog("Очистка неполного Bionic-окружения...")
      prefix.deleteRecursively()
    }
    prefix.mkdirs()
    home.mkdirs()

    val zipFile = File(ctx.cacheDir, "termux-bootstrap-aarch64.zip")
    onLog("Скачивание Termux Bionic bootstrap (ARM64, ~35 МБ)...")
    val conn = (URL(BOOTSTRAP_URL).openConnection() as HttpURLConnection).apply {
      connectTimeout = 20_000
      readTimeout = 90_000
      instanceFollowRedirects = true
      setRequestProperty("User-Agent", "connectome-bionic/0.2")
    }
    try {
      val code = conn.responseCode
      if (code !in 200..299) {
        throw RuntimeException("HTTP $code при скачивании Termux bootstrap")
      }
      val total = conn.contentLengthLong
      val digest = MessageDigest.getInstance("SHA-256")
      var downloaded = 0L
      var lastPct = -10
      BufferedInputStream(conn.inputStream, 64 * 1024).use { input ->
        FileOutputStream(zipFile).use { output ->
          val buf = ByteArray(64 * 1024)
          while (true) {
            val n = input.read(buf)
            if (n <= 0) break
            digest.update(buf, 0, n)
            output.write(buf, 0, n)
            downloaded += n
            if (total > 0) {
              val pct = ((downloaded * 100) / total).toInt()
              if (pct >= lastPct + 10) {
                lastPct = pct
                onLog("Скачано: $pct% (${downloaded / (1024 * 1024)} МБ / ${total / (1024 * 1024)} МБ)")
              }
            }
          }
        }
      }
      val actualSha = digest.digest().joinToString("") { "%02x".format(it) }
      if (!actualSha.equals(BOOTSTRAP_SHA256, ignoreCase = true)) {
        zipFile.delete()
        throw RuntimeException("Ошибка SHA-256 Termux bootstrap: $actualSha")
      }
      onLog("SHA-256 проверен. Распаковка Bionic bootstrap...")
      extractBootstrapZip(zipFile, prefix, home)
      ensureRuntimeDirs(prefix, home)
      val rewritten = rewriteTextPrefixes(
        listOf(File(prefix, "bin"), File(prefix, "libexec"), File(prefix, "etc")),
        prefix.absolutePath,
        home.absolutePath,
      )
      onLog("Настроено путей/shebang в bootstrap: $rewritten")
      File(prefix, BIONIC_MARKER).writeText("termux-bootstrap-2026.12.27-r1\n")
      onLog("Termux Bionic bootstrap готов.")
    } finally {
      conn.disconnect()
      zipFile.delete()
    }
  }

  private fun ensureRuntimeDirs(prefix: File, home: File) {
    home.mkdirs()
    val tmp = File(prefix, "tmp").apply { mkdirs() }
    try {
      Os.chmod(tmp.absolutePath, 0b1_111_111_111) // 01777
    } catch (_: Exception) {
    }
    File(prefix, "bin").mkdirs()
    File(prefix, "lib").mkdirs()
  }

  private fun extractBootstrapZip(zipFile: File, prefix: File, home: File) {
    val rootCanonical = prefix.canonicalPath
    val symlinks = ArrayList<Pair<String, String>>(128)
    val buf = ByteArray(64 * 1024)

    ZipInputStream(BufferedInputStream(FileInputStream(zipFile), 64 * 1024)).use { zis ->
      while (true) {
        val entry = zis.nextEntry ?: break
        val rawName = entry.name.removePrefix("./").trimStart('/')
        if (rawName.isEmpty() || rawName.split('/').any { it == ".." }) {
          zis.closeEntry()
          continue
        }
        if (rawName == "SYMLINKS.txt") {
          val reader = BufferedReader(InputStreamReader(zis, StandardCharsets.UTF_8))
          while (true) {
            val line = reader.readLine() ?: break
            val parts = line.split('\u2190', limit = 2)
            if (parts.size != 2) continue
            val oldRaw = parts[0]
            val linkRel = parts[1].removePrefix("./").trimStart('/')
            if (linkRel.isEmpty() || linkRel.split('/').any { it == ".." }) continue
            val oldMapped = rewriteSymlinkTarget(oldRaw, prefix.absolutePath, home.absolutePath)
            symlinks.add(oldMapped to linkRel)
          }
          zis.closeEntry()
          continue
        }

        val target = File(prefix, rawName)
        if (!isInsideRoot(rootCanonical, target)) {
          zis.closeEntry()
          continue
        }

        if (entry.isDirectory) {
          target.mkdirs()
        } else {
          target.parentFile?.mkdirs()
          if (target.exists()) target.delete()
          FileOutputStream(target).use { out ->
            while (true) {
              val n = zis.read(buf)
              if (n <= 0) break
              out.write(buf, 0, n)
            }
          }
          if (rawName.startsWith("bin/") ||
            rawName.startsWith("libexec/") ||
            rawName.startsWith("lib/apt/methods/") ||
            rawName == "lib/apt/apt-helper"
          ) {
            try {
              Os.chmod(target.absolutePath, 0b111_101_101) // 0755
            } catch (_: Exception) {
            }
          }
        }
        zis.closeEntry()
      }
    }

    for ((oldPath, linkRel) in symlinks) {
      val linkFile = File(prefix, linkRel)
      if (!isInsideRoot(rootCanonical, linkFile)) continue
      linkFile.parentFile?.mkdirs()
      try {
        if (linkFile.exists() || isSymlink(linkFile)) linkFile.delete()
        Os.symlink(oldPath, linkFile.absolutePath)
      } catch (_: Exception) {
      }
    }
  }

  private fun isSymlink(file: File): Boolean {
    return try {
      val st = Os.lstat(file.absolutePath)
      (st.st_mode and 0xF000) == 0xA000
    } catch (_: Exception) {
      false
    }
  }

  private fun isInsideRoot(rootCanonical: String, file: File): Boolean {
    return try {
      val parentCanonical = file.parentFile?.canonicalPath ?: return false
      parentCanonical == rootCanonical || parentCanonical.startsWith("$rootCanonical${File.separator}")
    } catch (_: Exception) {
      false
    }
  }

  private fun rewriteSymlinkTarget(target: String, prefixStr: String, homeStr: String): String {
    return when {
      target.startsWith(TERMUX_PREFIX) -> prefixStr + target.removePrefix(TERMUX_PREFIX)
      target.startsWith(TERMUX_PREFIX_USER0) -> prefixStr + target.removePrefix(TERMUX_PREFIX_USER0)
      target.startsWith(TERMUX_HOME) -> homeStr + target.removePrefix(TERMUX_HOME)
      target.startsWith(TERMUX_HOME_USER0) -> homeStr + target.removePrefix(TERMUX_HOME_USER0)
      else -> target
    }
  }

  fun rewriteTextPrefixes(roots: List<File>, prefixStr: String, homeStr: String): Int {
    var count = 0
    val stack = ArrayDeque<File>()
    for (r in roots) {
      if (r.exists()) stack.addLast(r)
    }
    while (stack.isNotEmpty()) {
      val f = stack.removeLast()
      if (isSymlink(f)) {
        try {
          val target = Os.readlink(f.absolutePath)
          val updated = rewriteSymlinkTarget(target, prefixStr, homeStr)
          if (updated != target) {
            f.delete()
            Os.symlink(updated, f.absolutePath)
            count++
          }
        } catch (_: Exception) {
        }
        continue
      }
      if (f.isDirectory) {
        f.listFiles()?.forEach { stack.addLast(it) }
        continue
      }
      if (!f.isFile || f.length() == 0L || f.length() > 64L * 1024 * 1024) continue
      try {
        val bytes = f.readBytes()
        if (bytes.size >= 4 &&
          bytes[0] == 0x7f.toByte() &&
          bytes[1] == 'E'.code.toByte() &&
          bytes[2] == 'L'.code.toByte() &&
          bytes[3] == 'F'.code.toByte()
        ) {
          continue
        }
        val probe = minOf(bytes.size, 8192)
        var hasNul = false
        for (i in 0 until probe) {
          if (bytes[i] == 0.toByte()) {
            hasNul = true
            break
          }
        }
        if (hasNul) continue
        val text = String(bytes, StandardCharsets.UTF_8)
        var updated = text
        if (updated.contains(TERMUX_PREFIX) ||
          updated.contains(TERMUX_HOME) ||
          updated.contains(TERMUX_PREFIX_USER0) ||
          updated.contains(TERMUX_HOME_USER0)
        ) {
          updated = updated
            .replace(TERMUX_PREFIX, prefixStr)
            .replace(TERMUX_PREFIX_USER0, prefixStr)
            .replace(TERMUX_HOME, homeStr)
            .replace(TERMUX_HOME_USER0, homeStr)
        }
        updated = rewriteShebang(updated, prefixStr)
        if (updated !== text && updated != text) {
          f.writeText(updated, StandardCharsets.UTF_8)
          count++
        }
      } catch (_: Exception) {
      }
    }
    return count
  }

  private fun rewriteShebang(text: String, prefixStr: String): String {
    if (!text.startsWith("#!")) return text
    val nl = text.indexOf('\n').let { if (it < 0) text.length else it }
    val raw = text.substring(2, nl)
    val cr = if (raw.endsWith("\r")) "\r" else ""
    val trimmed = raw.trim().trimEnd('\r')
    val replacement = when {
      trimmed.startsWith("/usr/bin/env ") -> {
        val tool = trimmed.removePrefix("/usr/bin/env ").trim()
        if (tool in setOf("node", "sh", "bash", "python", "python3", "perl")) {
          "#!$prefixStr/bin/$tool"
        } else {
          "#!$prefixStr/bin/env $tool"
        }
      }
      trimmed.startsWith("$prefixStr/bin/env ") -> {
        val tool = trimmed.removePrefix("$prefixStr/bin/env ").trim()
        if (tool in setOf("node", "sh", "bash", "python", "python3", "perl")) {
          "#!$prefixStr/bin/$tool"
        } else {
          return text
        }
      }
      trimmed == "/bin/sh" || trimmed == "/usr/bin/sh" -> "#!$prefixStr/bin/sh"
      trimmed == "/bin/bash" || trimmed == "/usr/bin/bash" -> "#!$prefixStr/bin/bash"
      else -> return text
    }
    return replacement + cr + text.substring(nl)
  }
}

internal object TerminalSessionBridge {
  @Volatile private var activeActivity: WeakReference<LinuxTerminalActivity>? = null
  @Volatile private var bootstrapInvoke: Invoke? = null
  @Volatile private var execInvoke: Invoke? = null

  fun attach(activity: LinuxTerminalActivity) {
    activeActivity = WeakReference(activity)
  }

  fun detach(activity: LinuxTerminalActivity, exitCode: Int) {
    if (activeActivity?.get() === activity) {
      activeActivity = null
    }
    bootstrapInvoke?.let {
      bootstrapInvoke = null
      it.reject("Терминал закрыт")
    }
    execInvoke?.let {
      execInvoke = null
      it.resolve(JSObject().put("ok", exitCode == 0).put("exitCode", exitCode))
    }
  }

  fun current(): LinuxTerminalActivity? = activeActivity?.get()

  fun setBootstrapInvoke(invoke: Invoke?) {
    bootstrapInvoke = invoke
  }

  fun resolveBootstrap(ok: Boolean, error: String? = null) {
    val inv = bootstrapInvoke ?: return
    bootstrapInvoke = null
    if (ok) {
      inv.resolve(JSObject().put("ok", true))
    } else {
      inv.reject(error ?: "Ошибка bootstrap")
    }
  }

  fun setExecInvoke(invoke: Invoke?) {
    execInvoke = invoke
  }

  fun resolveExec(ok: Boolean, exitCode: Int) {
    val inv = execInvoke ?: return
    execInvoke = null
    inv.resolve(JSObject().put("ok", ok).put("exitCode", exitCode))
  }
}

@TauriPlugin
class LinuxRuntimePlugin(private val activity: Activity) : Plugin(activity) {
  private val foregroundRefs = AtomicInteger(0)

  @Command
  fun getEnv(invoke: Invoke) {
    val obj = JSObject()
      .put("prefixDir", BionicRuntimePaths.prefixDir(activity).absolutePath)
      .put("homeDir", BionicRuntimePaths.homeDir(activity).absolutePath)
      .put("tmpDir", BionicRuntimePaths.tmpDir(activity).absolutePath)
      .put("hostFilesDir", BionicRuntimePaths.hostFilesDir(activity).absolutePath)
      .put("bionicReady", BionicRuntimePaths.isBionicReady(activity))
      .put("nodeReady", BionicRuntimePaths.isNodeReady(activity))
    invoke.resolve(obj)
  }

  @Command
  fun setForegroundActive(invoke: Invoke) {
    val active = invoke.getArgs().getBoolean("active", false)
    val label = invoke.getArgs().getString("text", "Выполняется задача CLI/MCP").orEmpty()
    if (active) {
      if (foregroundRefs.getAndIncrement() == 0) {
        LinuxRuntimeService.start(activity, label)
      }
    } else {
      val left = foregroundRefs.decrementAndGet().coerceAtLeast(0)
      foregroundRefs.set(left)
      if (left == 0) {
        LinuxRuntimeService.stop(activity)
      }
    }
    invoke.resolve()
  }

  @Command
  fun updateSyncNotification(invoke: Invoke) {
    val args = invoke.getArgs()
    val active = args.getBoolean("active", false)
    if (!active) {
      SyncForegroundService.stop(activity)
      invoke.resolve()
      return
    }
    val lines = ArrayList<String>()
    val linesArr = args.optJSONArray("lines")
    if (linesArr != null) {
      for (i in 0 until linesArr.length()) {
        val line = linesArr.optString(i, "")
        if (line.isNotBlank()) lines.add(line)
      }
    }
    val stages = ArrayList<String>()
    val stagesArr = args.optJSONArray("stages")
    if (stagesArr != null) {
      for (i in 0 until stagesArr.length()) {
        val stage = stagesArr.optString(i, "")
        if (stage.isNotBlank()) stages.add(stage)
      }
    }
    val weightsArr = args.optJSONArray("stageWeights")
    val stageWeights = if (weightsArr != null && weightsArr.length() > 0) {
      IntArray(weightsArr.length()) { i -> weightsArr.optInt(i, 25).coerceAtLeast(1) }
    } else {
      intArrayOf(100)
    }
    val max = args.optInt("max", 100)
    val payload = SyncNotificationPayload(
      title = args.getString("title", "Синхронизация Connectome").orEmpty(),
      text = args.getString("text", "Выполняется синхронизация…").orEmpty(),
      badge = args.getString("badge", "").orEmpty(),
      stageLabel = args.getString("stageLabel", "").orEmpty(),
      lines = lines,
      progress = args.optInt("progress", 0),
      max = max,
      indeterminate = args.getBoolean("indeterminate", false),
      stages = stages,
      stageWeights = stageWeights,
      stageIndex = args.optInt("stageIndex", 0),
    )
    SyncForegroundService.update(activity, payload)
    invoke.resolve()
  }

  @Command
  fun showSyncResult(invoke: Invoke) {
    val args = invoke.getArgs()
    val id = args.optInt("id", 4203)
    val title = args.getString("title", "Синхронизация").orEmpty()
    val text = args.getString("text", "").orEmpty()
    val isError = args.getBoolean("isError", false)
    if (text.isNotBlank()) {
      SyncForegroundService.showResult(activity, id, title, text, isError)
    }
    invoke.resolve()
  }

  @Command
  fun openTerminal(invoke: Invoke) {
    val args = invoke.getArgs()
    val title = args.getString("title", "Bionic (Termux)").orEmpty()
    val command = args.getString("command", "").orEmpty()
    val cwd = args.getString("cwd", "").orEmpty()
    val bootstrapFirst = args.getBoolean("bootstrapFirst", false)
    val waitForHost = args.getBoolean("waitForHost", false)
    val envJson = args.getJSObject("env")?.toString() ?: "{}"

    val intent = Intent(activity, LinuxTerminalActivity::class.java).apply {
      putExtra(LinuxTerminalActivity.EXTRA_TITLE, title)
      putExtra(LinuxTerminalActivity.EXTRA_COMMAND, command)
      putExtra(LinuxTerminalActivity.EXTRA_CWD, cwd)
      putExtra(LinuxTerminalActivity.EXTRA_ENV_JSON, envJson)
      putExtra(LinuxTerminalActivity.EXTRA_BOOTSTRAP_FIRST, bootstrapFirst)
      putExtra(LinuxTerminalActivity.EXTRA_WAIT_FOR_HOST, waitForHost)
    }

    if (waitForHost) {
      TerminalSessionBridge.setBootstrapInvoke(invoke)
      activity.runOnUiThread {
        try {
          activity.startActivity(intent)
        } catch (ex: Exception) {
          TerminalSessionBridge.setBootstrapInvoke(null)
          invoke.reject("Не удалось открыть терминал: ${ex.message}", ex)
        }
      }
      return
    }

    activity.runOnUiThread {
      try {
        startActivityForResult(invoke, intent, "onTerminalClosed")
      } catch (ex: Exception) {
        invoke.reject("Не удалось открыть терминал: ${ex.message}", ex)
      }
    }
  }

  @Command
  fun emitLog(invoke: Invoke) {
    val line = invoke.getArgs().getString("line", "").orEmpty()
    val status = invoke.getArgs().getString("status", null)
    val term = TerminalSessionBridge.current()
    if (term != null) {
      if (line.isNotEmpty()) term.postLog(line)
      if (!status.isNullOrEmpty()) term.postStatus(status)
    }
    invoke.resolve()
  }

  @Command
  fun execInTerminal(invoke: Invoke) {
    val args = invoke.getArgs()
    val command = args.getString("command", "").orEmpty()
    val cwd = args.getString("cwd", "").orEmpty()
    val envJson = args.getJSObject("env")?.toString() ?: "{}"
    val term = TerminalSessionBridge.current()
    if (term == null) {
      invoke.reject("Терминал не открыт")
      return
    }
    TerminalSessionBridge.setExecInvoke(invoke)
    term.runHostedCommand(command, envJson, cwd)
  }

  @Command
  fun failTerminal(invoke: Invoke) {
    val error = invoke.getArgs().getString("error", "Ошибка").orEmpty()
    val term = TerminalSessionBridge.current()
    if (term != null) {
      term.postError(error)
    }
    invoke.resolve()
  }

  @ActivityCallback
  fun onTerminalClosed(invoke: Invoke, result: ActivityResult) {
    val exitCode = result.data?.getIntExtra(LinuxTerminalActivity.EXTRA_EXIT_CODE, -1) ?: -1
    val ok = result.resultCode == Activity.RESULT_OK && exitCode == 0
    invoke.resolve(
      JSObject()
        .put("ok", ok)
        .put("exitCode", exitCode)
        .put("bionicReady", BionicRuntimePaths.isBionicReady(activity))
        .put("nodeReady", BionicRuntimePaths.isNodeReady(activity)),
    )
  }
}
