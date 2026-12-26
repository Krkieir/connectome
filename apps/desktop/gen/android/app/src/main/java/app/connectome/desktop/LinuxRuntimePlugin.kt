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
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicInteger
import java.util.zip.GZIPInputStream

internal object LinuxRuntimePaths {
  const val UBUNTU_URL =
    "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/ubuntu-base-24.04.5-base-arm64.tar.gz"
  const val UBUNTU_SHA256 = "a91d5a93010193712d346d761372b7c9db6dfcf093893161c64ca107f05914f2"
  const val ROOTFS_MARKER = ".connectome-rootfs-v1"
  const val NODE_MARKER = ".connectome-node-v1"
  const val DEFAULT_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

  fun libDir(ctx: Context): File = File(ctx.applicationInfo.nativeLibraryDir)
  fun prootBin(ctx: Context): File = File(libDir(ctx), "libproot.so")
  fun loaderBin(ctx: Context): File = File(libDir(ctx), "libproot_loader.so")
  fun loader32Bin(ctx: Context): File = File(libDir(ctx), "libproot_loader32.so")
  fun rootfsDir(ctx: Context): File = File(ctx.filesDir, "linux-rootfs")
  fun tmpDir(ctx: Context): File = File(ctx.cacheDir, "proot-tmp").apply { mkdirs() }
  fun hostCacheDir(ctx: Context): File = ctx.filesDir

  fun isRootfsReady(ctx: Context): Boolean = File(rootfsDir(ctx), ROOTFS_MARKER).isFile
  fun isNodeReady(ctx: Context): Boolean = File(rootfsDir(ctx), NODE_MARKER).isFile

  fun buildProotCommand(
    ctx: Context,
    guestCommand: List<String>,
    guestEnv: Map<String, String> = emptyMap(),
    cwd: String = "/root",
  ): List<String> {
    val rootfs = rootfsDir(ctx)
    val tmp = tmpDir(ctx)
    val hostFiles = hostCacheDir(ctx)
    val args = ArrayList<String>()
    args.add(prootBin(ctx).absolutePath)
    args.add("--link2symlink")
    args.add("-0")
    args.add("-r")
    args.add(rootfs.absolutePath)
    args.add("-b")
    args.add("/dev")
    args.add("-b")
    args.add("/proc")
    args.add("-b")
    args.add("/sys")
    args.add("-b")
    args.add("${hostFiles.absolutePath}:${hostFiles.absolutePath}")
    args.add("-b")
    args.add("${tmp.absolutePath}:/tmp")
    args.add("-w")
    args.add(cwd.ifBlank { "/root" })
    args.add("/usr/bin/env")
    args.add("-i")
    args.add("HOME=/root")
    args.add("TERM=xterm-256color")
    args.add("LANG=C.UTF-8")
    args.add("TMPDIR=/tmp")
    args.add("PATH=$DEFAULT_PATH")
    for ((k, v) in guestEnv) {
      if (k.isNotBlank()) args.add("$k=$v")
    }
    args.addAll(guestCommand)
    return args
  }

  fun configureProotHostEnv(ctx: Context, pb: ProcessBuilder) {
    val env = pb.environment()
    env["LD_LIBRARY_PATH"] = libDir(ctx).absolutePath
    env["PROOT_LOADER"] = loaderBin(ctx).absolutePath
    env["PROOT_LOADER_32"] = loader32Bin(ctx).absolutePath
    env["PROOT_TMP_DIR"] = tmpDir(ctx).absolutePath
    env.remove("LD_PRELOAD")
  }

  fun ensureRootfsConfig(rootfs: File) {
    val etc = File(rootfs, "etc").apply { mkdirs() }
    File(etc, "resolv.conf").writeText("nameserver 1.1.1.1\nnameserver 8.8.8.8\n")
    File(etc, "hosts").writeText("127.0.0.1 localhost\n::1 localhost ip6-localhost ip6-loopback\n")
    val tmp = File(rootfs, "tmp").apply { mkdirs() }
    try {
      Os.chmod(tmp.absolutePath, 0b1_111_111_111) // 01777
    } catch (_: Exception) {
    }
    File(rootfs, "root").mkdirs()
  }

  fun downloadAndExtractUbuntu(ctx: Context, onLog: (String) -> Unit) {
    val rootfs = rootfsDir(ctx)
    if (isRootfsReady(ctx)) {
      ensureRootfsConfig(rootfs)
      return
    }
    if (rootfs.exists()) {
      onLog("Очистка неполного rootfs...")
      rootfs.deleteRecursively()
    }
    rootfs.mkdirs()

    val tarball = File(tmpDir(ctx), "ubuntu-base-24.04-arm64.tar.gz")
    onLog("Скачивание Ubuntu 24.04.5 ARM64 (~30 МБ)...")
    val conn = (URL(UBUNTU_URL).openConnection() as HttpURLConnection).apply {
      connectTimeout = 20_000
      readTimeout = 60_000
      instanceFollowRedirects = true
    }
    try {
      val code = conn.responseCode
      if (code !in 200..299) {
        throw RuntimeException("HTTP $code при скачивании Ubuntu rootfs")
      }
      val total = conn.contentLengthLong
      val digest = MessageDigest.getInstance("SHA-256")
      var downloaded = 0L
      var lastPct = -10
      BufferedInputStream(conn.inputStream, 64 * 1024).use { input ->
        FileOutputStream(tarball).use { output ->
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
      if (!actualSha.equals(UBUNTU_SHA256, ignoreCase = true)) {
        tarball.delete()
        throw RuntimeException("Ошибка SHA-256 Ubuntu rootfs: $actualSha")
      }
      onLog("SHA-256 проверен. Распаковка rootfs...")
      extractTarGz(tarball, rootfs)
      ensureRootfsConfig(rootfs)
      File(rootfs, ROOTFS_MARKER).writeText("ubuntu-24.04.5-arm64\n")
      onLog("Ubuntu rootfs готов.")
    } finally {
      conn.disconnect()
      tarball.delete()
    }
  }

  private fun extractTarGz(tarGz: File, destRoot: File) {
    val rootCanonical = destRoot.canonicalPath
    GZIPInputStream(BufferedInputStream(FileInputStream(tarGz), 64 * 1024)).use { gis ->
      val header = ByteArray(512)
      var longName: String? = null
      var longLink: String? = null
      var paxPath: String? = null
      var paxLink: String? = null
      val buf = ByteArray(64 * 1024)

      while (readFully(gis, header, 512) == 512) {
        if (header.all { it == 0.toByte() }) break
        val rawName = parseTarString(header, 0, 100)
        val prefix = parseTarString(header, 345, 155)
        val defaultName = if (prefix.isNotEmpty()) "$prefix/$rawName" else rawName
        val size = parseTarOctal(header, 124, 12)
        val mode = parseTarOctal(header, 100, 8).toInt() and 0x1FF
        val typeFlag = header[156].toInt().toChar()
        val defaultLink = parseTarString(header, 157, 100)

        val name = paxPath ?: longName ?: defaultName
        val linkName = paxLink ?: longLink ?: defaultLink

        when (typeFlag) {
          'L' -> {
            longName = readEntryBytes(gis, size).toString(StandardCharsets.UTF_8).trimEnd('\u0000', '\n')
            skipTarPadding(gis, size)
            continue
          }
          'K' -> {
            longLink = readEntryBytes(gis, size).toString(StandardCharsets.UTF_8).trimEnd('\u0000', '\n')
            skipTarPadding(gis, size)
            continue
          }
          'x', 'g' -> {
            val paxText = readEntryBytes(gis, size).toString(StandardCharsets.UTF_8)
            skipTarPadding(gis, size)
            if (typeFlag == 'x') {
              for (line in paxText.split('\n')) {
                val sp = line.indexOf(' ')
                if (sp <= 0) continue
                val kv = line.substring(sp + 1)
                val eq = kv.indexOf('=')
                if (eq <= 0) continue
                val k = kv.substring(0, eq)
                val v = kv.substring(eq + 1)
                if (k == "path") paxPath = v
                if (k == "linkpath") paxLink = v
              }
            }
            continue
          }
        }

        longName = null
        longLink = null
        paxPath = null
        paxLink = null

        val cleanName = name.removePrefix("./").trimStart('/')
        if (cleanName.isEmpty() || cleanName == "." || cleanName.split('/').any { it == ".." }) {
          skipTarDataAndPadding(gis, size)
          continue
        }

        val targetFile = File(destRoot, cleanName)
        if (!isInsideRoot(rootCanonical, targetFile)) {
          skipTarDataAndPadding(gis, size)
          continue
        }

        when (typeFlag) {
          '5' -> {
            targetFile.mkdirs()
            if (mode != 0) try { Os.chmod(targetFile.absolutePath, mode) } catch (_: Exception) {}
            skipTarDataAndPadding(gis, size)
          }
          '2' -> {
            targetFile.parentFile?.mkdirs()
            if (targetFile.exists()) targetFile.delete()
            try {
              Os.symlink(linkName, targetFile.absolutePath)
            } catch (_: Exception) {
            }
            skipTarDataAndPadding(gis, size)
          }
          '1' -> {
            targetFile.parentFile?.mkdirs()
            val cleanLink = linkName.removePrefix("./").trimStart('/')
            val src = File(destRoot, cleanLink)
            if (src.isFile && isInsideRoot(rootCanonical, src)) {
              try {
                if (targetFile.exists()) targetFile.delete()
                Os.symlink(src.absolutePath, targetFile.absolutePath)
              } catch (_: Exception) {
                try { src.copyTo(targetFile, overwrite = true) } catch (_: Exception) {}
              }
            }
            skipTarDataAndPadding(gis, size)
          }
          '0', '\u0000' -> {
            targetFile.parentFile?.mkdirs()
            if (targetFile.exists()) targetFile.delete()
            FileOutputStream(targetFile).use { out ->
              var remaining = size
              while (remaining > 0) {
                val want = minOf(remaining, buf.size.toLong()).toInt()
                val n = gis.read(buf, 0, want)
                if (n <= 0) break
                out.write(buf, 0, n)
                remaining -= n
              }
            }
            skipTarPadding(gis, size)
            if (mode != 0) try { Os.chmod(targetFile.absolutePath, mode) } catch (_: Exception) {}
          }
          else -> {
            skipTarDataAndPadding(gis, size)
          }
        }
      }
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

  private fun readFully(input: InputStream, dest: ByteArray, len: Int): Int {
    var total = 0
    while (total < len) {
      val n = input.read(dest, total, len - total)
      if (n <= 0) break
      total += n
    }
    return total
  }

  private fun readEntryBytes(input: InputStream, size: Long): ByteArray {
    val len = size.coerceIn(0, 1024 * 1024).toInt()
    val out = ByteArray(len)
    readFully(input, out, len)
    return out
  }

  private fun skipTarPadding(input: InputStream, size: Long) {
    val rem = size % 512L
    if (rem != 0L) {
      skipExact(input, 512L - rem)
    }
  }

  private fun skipTarDataAndPadding(input: InputStream, size: Long) {
    if (size > 0L) skipExact(input, size)
    skipTarPadding(input, size)
  }

  private fun skipExact(input: InputStream, count: Long) {
    var left = count
    val scratch = ByteArray(8192)
    while (left > 0) {
      val n = input.read(scratch, 0, minOf(left, scratch.size.toLong()).toInt())
      if (n <= 0) break
      left -= n
    }
  }

  private fun parseTarString(header: ByteArray, offset: Int, len: Int): String {
    var end = offset
    val max = offset + len
    while (end < max && header[end] != 0.toByte()) end++
    return String(header, offset, end - offset, StandardCharsets.UTF_8)
  }

  private fun parseTarOctal(header: ByteArray, offset: Int, len: Int): Long {
    val raw = parseTarString(header, offset, len).trim()
    if (raw.isEmpty()) return 0L
    return try {
      raw.toLong(8)
    } catch (_: Exception) {
      0L
    }
  }
}

@TauriPlugin
class LinuxRuntimePlugin(private val activity: Activity) : Plugin(activity) {
  private val foregroundRefs = AtomicInteger(0)

  @Command
  fun getEnv(invoke: Invoke) {
    val obj = JSObject()
      .put("prootBin", LinuxRuntimePaths.prootBin(activity).absolutePath)
      .put("loaderBin", LinuxRuntimePaths.loaderBin(activity).absolutePath)
      .put("loader32Bin", LinuxRuntimePaths.loader32Bin(activity).absolutePath)
      .put("libDir", LinuxRuntimePaths.libDir(activity).absolutePath)
      .put("tmpDir", LinuxRuntimePaths.tmpDir(activity).absolutePath)
      .put("rootfsDir", LinuxRuntimePaths.rootfsDir(activity).absolutePath)
      .put("hostCacheDir", LinuxRuntimePaths.hostCacheDir(activity).absolutePath)
      .put("rootfsReady", LinuxRuntimePaths.isRootfsReady(activity))
      .put("nodeReady", LinuxRuntimePaths.isNodeReady(activity))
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
  fun openTerminal(invoke: Invoke) {
    val args = invoke.getArgs()
    val title = args.getString("title", "Linux (proot)").orEmpty()
    val command = args.getString("command", "").orEmpty()
    val cwd = args.getString("cwd", "/root").orEmpty()
    val bootstrapFirst = args.getBoolean("bootstrapFirst", false)
    val envJson = args.getJSObject("env")?.toString() ?: "{}"

    val intent = Intent(activity, LinuxTerminalActivity::class.java).apply {
      putExtra(LinuxTerminalActivity.EXTRA_TITLE, title)
      putExtra(LinuxTerminalActivity.EXTRA_COMMAND, command)
      putExtra(LinuxTerminalActivity.EXTRA_CWD, cwd)
      putExtra(LinuxTerminalActivity.EXTRA_ENV_JSON, envJson)
      putExtra(LinuxTerminalActivity.EXTRA_BOOTSTRAP_FIRST, bootstrapFirst)
    }

    activity.runOnUiThread {
      try {
        startActivityForResult(invoke, intent, "onTerminalClosed")
      } catch (ex: Exception) {
        invoke.reject("Не удалось открыть терминал: ${ex.message}", ex)
      }
    }
  }

  @ActivityCallback
  fun onTerminalClosed(invoke: Invoke, result: ActivityResult) {
    val exitCode = result.data?.getIntExtra(LinuxTerminalActivity.EXTRA_EXIT_CODE, -1) ?: -1
    val ok = result.resultCode == Activity.RESULT_OK && exitCode == 0
    invoke.resolve(
      JSObject()
        .put("ok", ok)
        .put("exitCode", exitCode)
        .put("rootfsReady", LinuxRuntimePaths.isRootfsReady(activity))
        .put("nodeReady", LinuxRuntimePaths.isNodeReady(activity)),
    )
  }
}
