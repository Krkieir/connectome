package app.connectome.desktop

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.TextUtils
import android.text.util.Linkify
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.util.concurrent.atomic.AtomicBoolean

class LinuxTerminalActivity : AppCompatActivity() {

  companion object {
    const val EXTRA_TITLE = "title"
    const val EXTRA_COMMAND = "command"
    const val EXTRA_CWD = "cwd"
    const val EXTRA_ENV_JSON = "env_json"
    const val EXTRA_BOOTSTRAP_FIRST = "bootstrap_first"
    const val EXTRA_WAIT_FOR_HOST = "wait_for_host"
    const val EXTRA_EXIT_CODE = "exit_code"

    private val ANSI_RE = Regex("\\u001B\\[[;\\d]*[ -/]*[@-~]")
    private const val MAX_LOG_CHARS = 120_000
  }

  private lateinit var outputView: TextView
  private lateinit var scrollView: ScrollView
  private lateinit var inputView: EditText
  private lateinit var statusView: TextView

  private val logBuffer = StringBuilder()
  private val destroyed = AtomicBoolean(false)
  private val hostedMode = AtomicBoolean(false)
  @Volatile private var currentProcess: Process? = null
  @Volatile private var processWriter: OutputStreamWriter? = null
  private var lastExitCode: Int = -1

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    val titleText = intent.getStringExtra(EXTRA_TITLE).orEmpty().ifBlank { "Bionic (Termux)" }
    val shellCommand = intent.getStringExtra(EXTRA_COMMAND).orEmpty()
    val cwd = intent.getStringExtra(EXTRA_CWD).orEmpty()
    val envJson = intent.getStringExtra(EXTRA_ENV_JSON).orEmpty().ifBlank { "{}" }
    val bootstrapFirst = intent.getBooleanExtra(EXTRA_BOOTSTRAP_FIRST, false)
    val waitForHost = intent.getBooleanExtra(EXTRA_WAIT_FOR_HOST, false)
    hostedMode.set(waitForHost)

    val bg = Color.parseColor("#0F1011")
    val bar = Color.parseColor("#18191B")
    val border = Color.parseColor("#2B2D31")
    val fg = Color.parseColor("#E6E8EC")
    val muted = Color.parseColor("#9AA0A6")
    val accent = Color.parseColor("#E6E8EC")
    val accentFg = Color.parseColor("#0F1011")

    val root = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setBackgroundColor(bg)
      layoutParams = ViewGroup.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.MATCH_PARENT,
      )
    }

    val topContainer = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      setBackgroundColor(bar)
    }
    val topBar = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setPadding(dp(12), dp(6), dp(8), dp(6))
      minimumHeight = dp(52)
    }

    val titleCol = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
    }
    val titleView = TextView(this).apply {
      text = titleText
      setTextColor(fg)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
      setTypeface(null, Typeface.BOLD)
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
    }
    statusView = TextView(this).apply {
      text = "Запуск..."
      setTextColor(muted)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
      maxLines = 1
    }
    titleCol.addView(titleView)
    titleCol.addView(statusView)

    val ctrlCBtn = makePillButton("Ctrl+C", border, fg) { sendCtrlC() }
    val closeBtn = makePillButton("Закрыть", accent, accentFg) { finishWithResult() }

    topBar.addView(titleCol)
    topBar.addView(ctrlCBtn)
    topBar.addView(closeBtn)

    val divider = View(this).apply {
      setBackgroundColor(border)
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1))
    }
    topContainer.addView(topBar)
    topContainer.addView(divider)

    scrollView = ScrollView(this).apply {
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
      isFillViewport = true
    }
    outputView = TextView(this).apply {
      setTextColor(fg)
      setLinkTextColor(Color.parseColor("#8AB4F8"))
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
      typeface = Typeface.MONOSPACE
      setTextIsSelectable(true)
      setPadding(dp(12), dp(10), dp(12), dp(10))
      autoLinkMask = Linkify.WEB_URLS
    }
    scrollView.addView(outputView)

    val inputContainer = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      setBackgroundColor(bar)
      setPadding(dp(10), dp(8), dp(10), dp(8))
    }
    inputView = EditText(this).apply {
      hint = "Ввод для процесса..."
      setHintTextColor(muted)
      setTextColor(fg)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
      typeface = Typeface.MONOSPACE
      isSingleLine = true
      imeOptions = EditorInfo.IME_ACTION_SEND
      background = GradientDrawable().apply {
        setColor(bg)
        setStroke(dp(1), border)
        cornerRadius = dp(10).toFloat()
      }
      setPadding(dp(12), dp(8), dp(12), dp(8))
      layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
      setOnEditorActionListener { _, actionId, event ->
        if (actionId == EditorInfo.IME_ACTION_SEND || event?.keyCode == KeyEvent.KEYCODE_ENTER) {
          sendInputLine()
          true
        } else {
          false
        }
      }
    }
    val sendBtn = makePillButton("↵", accent, accentFg) { sendInputLine() }
    inputContainer.addView(inputView)
    inputContainer.addView(sendBtn)

    root.addView(topContainer)
    root.addView(scrollView)
    root.addView(inputContainer)

    ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      topContainer.setPadding(bars.left, bars.top, bars.right, 0)
      scrollView.setPadding(bars.left, 0, bars.right, 0)
      inputContainer.setPadding(
        bars.left + dp(10),
        dp(8),
        bars.right + dp(10),
        maxOf(bars.bottom, ime.bottom) + dp(8),
      )
      insets
    }

    setContentView(root)
    TerminalSessionBridge.attach(this)

    val extraEnv = parseEnvJson(envJson)
    LinuxRuntimeService.start(this, titleText)
    Thread {
      if (waitForHost) {
        runBootstrapOnly(bootstrapFirst)
      } else {
        runTask(bootstrapFirst, shellCommand, extraEnv, cwd)
      }
    }.start()
  }

  private fun runBootstrapOnly(bootstrapFirst: Boolean) {
    try {
      if (bootstrapFirst || !BionicRuntimePaths.isBionicReady(this)) {
        setStatus("Установка Termux Bionic...")
        BionicRuntimePaths.downloadAndExtractBootstrap(this) { msg -> appendLine(msg) }
      }
      setStatus("Установка пакетов (Node.js LTS, npm, Python, Git)...")
      TerminalSessionBridge.resolveBootstrap(true)
    } catch (ex: Exception) {
      lastExitCode = 1
      appendLine("\nОшибка bootstrap: ${ex.message}")
      setStatus("Ошибка bootstrap")
      TerminalSessionBridge.resolveBootstrap(false, ex.message)
      LinuxRuntimeService.stop(this)
    }
  }

  fun postLog(line: String) {
    appendLine(line)
  }

  fun postStatus(status: String) {
    setStatus(status)
  }

  fun postError(error: String) {
    lastExitCode = 1
    appendLine("\nОшибка: $error")
    setStatus("Ошибка")
    LinuxRuntimeService.stop(this)
  }

  fun runHostedCommand(shellCommand: String, envJson: String, cwd: String) {
    val extraEnv = parseEnvJson(envJson)
    Thread {
      try {
        if (shellCommand.isNotBlank()) {
          setStatus("Выполняется...")
          appendLine("\n$ $shellCommand")
          val code = runBionicShell(shellCommand, extraEnv, cwd)
          lastExitCode = code
          if (code == 0) {
            fixInstalledScripts()
          }
          appendLine("\n[Завершено с кодом $code]")
          setStatus(if (code == 0) "Готово (код 0)" else "Завершено с кодом $code")
        } else {
          lastExitCode = 0
          setStatus("Готово")
        }
      } catch (ex: Exception) {
        lastExitCode = 1
        appendLine("\nОшибка: ${ex.message}")
        setStatus("Ошибка")
      } finally {
        LinuxRuntimeService.stop(this)
      }
    }.start()
  }

  private fun runTask(
    bootstrapFirst: Boolean,
    shellCommand: String,
    extraEnv: Map<String, String>,
    cwd: String,
  ) {
    try {
      if (bootstrapFirst || !BionicRuntimePaths.isBionicReady(this)) {
        setStatus("Установка Termux Bionic...")
        BionicRuntimePaths.downloadAndExtractBootstrap(this) { msg -> appendLine(msg) }
      }
      if (shellCommand.isNotBlank()) {
        setStatus("Выполняется...")
        appendLine("$ $shellCommand")
        val code = runBionicShell(shellCommand, extraEnv, cwd)
        lastExitCode = code
        if (code == 0) {
          fixInstalledScripts()
        }
        appendLine("\n[Завершено с кодом $code]")
        setStatus(if (code == 0) "Готово (код 0)" else "Завершено с кодом $code")
      } else {
        lastExitCode = 0
        setStatus("Готово")
      }
    } catch (ex: Exception) {
      lastExitCode = 1
      appendLine("\nОшибка: ${ex.message}")
      setStatus("Ошибка")
    } finally {
      LinuxRuntimeService.stop(this)
    }
  }

  private fun runBionicShell(shellCommand: String, env: Map<String, String>, cwd: String): Int {
    val prefix = BionicRuntimePaths.prefixDir(this)
    val home = BionicRuntimePaths.homeDir(this)
    val sh = File(prefix, "bin/sh")
    if (!sh.exists()) {
      throw RuntimeException("Не найден Bionic shell: ${sh.absolutePath}")
    }
    val pb = ProcessBuilder(listOf(sh.absolutePath, "-c", shellCommand))
      .redirectErrorStream(true)
    val workDir = cwd.takeIf { it.isNotBlank() }?.let { File(it) }?.takeIf { it.isDirectory } ?: home
    pb.directory(workDir)
    BionicRuntimePaths.configureBionicEnv(this, pb, env)

    val proc = pb.start()
    currentProcess = proc
    processWriter = OutputStreamWriter(proc.outputStream, Charsets.UTF_8)
    BufferedReader(InputStreamReader(proc.inputStream, Charsets.UTF_8)).use { reader ->
      while (!destroyed.get()) {
        val line = reader.readLine() ?: break
        appendLine(line)
      }
    }
    val code = proc.waitFor()
    currentProcess = null
    processWriter = null
    return code
  }

  private fun fixInstalledScripts() {
    val prefix = BionicRuntimePaths.prefixDir(this)
    val home = BionicRuntimePaths.homeDir(this)
    BionicRuntimePaths.rewriteTextPrefixes(
      listOf(
        File(prefix, "bin"),
        File(prefix, "libexec"),
        File(prefix, "lib/node_modules"),
        File(prefix, "lib/opencode"),
        File(home, ".local/bin"),
        File(home, ".npm-global/bin"),
        File(home, ".opencode/bin"),
      ),
      prefix.absolutePath,
      home.absolutePath,
    )
  }

  private fun sendInputLine() {
    val text = inputView.text?.toString().orEmpty()
    inputView.setText("")
    appendLine("> $text")
    Thread {
      try {
        processWriter?.let { w ->
          w.write(text)
          w.write("\n")
          w.flush()
        }
      } catch (_: Exception) {
      }
    }.start()
  }

  private fun sendCtrlC() {
    try {
      currentProcess?.destroy()
      appendLine("^C")
    } catch (_: Exception) {
    }
  }

  private fun appendLine(raw: String) {
    if (destroyed.get()) return
    val clean = raw.replace(ANSI_RE, "")
    runOnUiThread {
      if (destroyed.get()) return@runOnUiThread
      if (logBuffer.isNotEmpty()) logBuffer.append('\n')
      logBuffer.append(clean)
      if (logBuffer.length > MAX_LOG_CHARS) {
        logBuffer.delete(0, logBuffer.length - MAX_LOG_CHARS)
      }
      outputView.text = logBuffer.toString()
      scrollView.post { scrollView.fullScroll(View.FOCUS_DOWN) }
    }
  }

  private fun setStatus(text: String) {
    runOnUiThread {
      if (!destroyed.get()) statusView.text = text
    }
  }

  private fun parseEnvJson(raw: String): Map<String, String> {
    return try {
      val obj = JSONObject(raw)
      val out = LinkedHashMap<String, String>()
      val keys = obj.keys()
      while (keys.hasNext()) {
        val k = keys.next()
        out[k] = obj.optString(k, "")
      }
      out
    } catch (_: Exception) {
      emptyMap()
    }
  }

  private fun makePillButton(label: String, bgColor: Int, fgColor: Int, onClick: () -> Unit): TextView {
    return TextView(this).apply {
      text = label
      setTextColor(fgColor)
      setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
      setTypeface(null, Typeface.BOLD)
      gravity = Gravity.CENTER
      setPadding(dp(12), dp(7), dp(12), dp(7))
      background = GradientDrawable().apply {
        setColor(bgColor)
        cornerRadius = dp(16).toFloat()
      }
      layoutParams = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
      ).apply {
        marginStart = dp(6)
      }
      isClickable = true
      isFocusable = true
      setOnClickListener { onClick() }
    }
  }

  private fun finishWithResult() {
    if (hostedMode.get()) {
      TerminalSessionBridge.resolveExec(lastExitCode == 0, lastExitCode)
    }
    val data = Intent().putExtra(EXTRA_EXIT_CODE, lastExitCode)
    setResult(if (lastExitCode == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED, data)
    finish()
  }

  override fun onDestroy() {
    destroyed.set(true)
    try {
      currentProcess?.destroy()
    } catch (_: Exception) {
    }
    TerminalSessionBridge.detach(this, lastExitCode)
    LinuxRuntimeService.stop(this)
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
