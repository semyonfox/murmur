package dev.local.murmur

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowInsets
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.view.inputmethod.EditorInfo
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.annotation.RequiresApi
import io.sentry.SpanStatus
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.Future
import kotlin.math.roundToInt

class MurmurAccessibilityService : AccessibilityService() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private val settings by lazy { AppSettings(this) }
    private val history by lazy { HistoryStore(this) }
    private val windowManager by lazy { getSystemService(Context.WINDOW_SERVICE) as WindowManager }
    private var bubble: LinearLayout? = null
    private var bubbleParams: WindowManager.LayoutParams? = null
    private var bubbleAttached = false
    private var bubbleIcon: ImageView? = null
    private var displayedBubbleIcon = R.drawable.ic_murmur_bubble
    private var bubbleTitle: TextView? = null
    private var cancelButton: TextView? = null
    private var bubbleTouchActive = false
    private var bubbleDragging = false
    private var touchStartX = 0f
    private var touchStartY = 0f
    private var windowStartX = 0
    private var windowStartY = 0
    private var capture: PcmRecorder? = null
    private var onDeviceSession: OnDeviceSpeechSession? = null
    private var liveSpeech: MlKitSpeech.LiveSession? = null
    private var engine = ""
    // the sentry trace for the current dictation, null when the build has no dsn
    @Volatile private var trace: DictationTrace? = null
    private var request: TranscriptionClient? = null
    private var chunked: ChunkedTranscription? = null
    @Volatile private var cleanupRequest: CleanupClient? = null
    private var requestTask: Future<*>? = null
    private var requestFile: File? = null
    private var recordingStartedAt = 0L
    private var recordingEndedAt = 0L
    private var stoppedAt = 0L
    private val bubbleDictation = BubbleDictation()
    private val session: Long get() = bubbleDictation.session
    private val mode: BubblePhase get() = bubbleDictation.phase
    private var message = ""
    private var destroyed = false
    private var readyReceiverRegistered = false

    private val refreshBubble = Runnable { syncBubble() }
    private val refreshTimer = object : Runnable {
        override fun run() {
            if (mode == BubblePhase.RECORDING) {
                renderBubble()
                mainHandler.postDelayed(this, 1_000)
            }
        }
    }
    private val clearMessage = Runnable {
        if (bubbleDictation.moveTo(session, BubblePhase.IDLE)) syncBubble()
    }
    private val readyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action != MurmurReadyService.ACTION_READY_STATE_CHANGED) return
            if (!MurmurReadyService.isActive) cancelCurrentWork()
            syncBubble()
        }
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (!readyReceiverRegistered) {
            registerReceiver(
                readyReceiver,
                IntentFilter(MurmurReadyService.ACTION_READY_STATE_CHANGED),
                Context.RECEIVER_NOT_EXPORTED,
            )
            readyReceiverRegistered = true
        }
        restoreReady()
        if (settings.useOnDeviceRecognition) MlKitSpeech.prewarm(settings.speechLanguage)
        syncBubble()
    }

    // android rebinds this service after the process is killed, but the ready
    // service and its in-memory flag are gone, which used to hide the bubble
    // until the user toggled it off and on again
    private fun restoreReady() {
        if (MurmurReadyService.isActive || !MurmurReadyService.isWanted(this) ||
            checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED
        ) return
        try {
            MurmurReadyService.start(this)
        } catch (error: Exception) {
            // background start was refused; the next bubble tap retries while it is on screen
            Diagnostics.warn("bubble", "could not restore the ready service", error)
        }
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || destroyed) return
        mainHandler.removeCallbacks(refreshBubble)
        mainHandler.post(refreshBubble)
        mainHandler.postDelayed(refreshBubble, 180)
    }

    override fun onInterrupt() {
        cancelCurrentWork()
        hideBubble()
    }

    override fun onDestroy() {
        destroyed = true
        cancelCurrentWork()
        mainHandler.removeCallbacksAndMessages(null)
        if (readyReceiverRegistered) unregisterReceiver(readyReceiver)
        readyReceiverRegistered = false
        hideBubble()
        worker.shutdownNow()
        super.onDestroy()
    }

    private fun syncBubble() {
        if (destroyed || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !bubbleAllowed()) {
            if (!destroyed && bubbleDictation.active) cancelCurrentWork(false)
            hideBubble()
            return
        }
        if (activeEditorIsSensitive()) {
            if (bubbleDictation.active) cancelCurrentWork(false)
            hideBubble()
            return
        }
        if (mode == BubblePhase.IDLE && focusedEditable() == null) {
            hideBubble()
            return
        }
        showBubble()
        renderBubble()
    }

    private fun bubbleAllowed(): Boolean =
        getSharedPreferences("murmur", Context.MODE_PRIVATE).getBoolean("bubble_disclosure_accepted", false) &&
            (MurmurReadyService.isActive || MurmurReadyService.isWanted(this))

    private fun focusedEditable(): FocusTarget? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return null
        val method = inputMethod ?: return null
        if (!method.currentInputStarted || method.currentInputConnection == null) return null
        val editor = method.currentInputEditorInfo ?: return null
        if (isSensitive(editor)) return null
        val node = windows.asSequence()
            .filter { it.type == AccessibilityWindowInfo.TYPE_APPLICATION && (it.isFocused || it.isActive) }
            .mapNotNull { it.root?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }
            .firstOrNull { it.packageName?.toString() == editor.packageName }
            ?: return null
        if (!node.isEditable || node.isPassword || node.packageName?.toString() != editor.packageName ||
            node.packageName?.toString() == packageName
        ) return null
        return FocusTarget(node, EditorIdentity(editor.packageName, editor.fieldId, editor.inputType))
    }

    private fun activeEditorIsSensitive(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
        val editor = inputMethod?.currentInputEditorInfo
        if (editor != null && isSensitive(editor)) return true
        return windows.asSequence()
            .filter { it.type == AccessibilityWindowInfo.TYPE_APPLICATION && (it.isFocused || it.isActive) }
            .mapNotNull { it.root?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }
            .any { it.isPassword }
    }

    private fun isSensitive(editor: EditorInfo): Boolean {
        if (editor.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0) return true
        if (editor.inputType and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return true
        val variation = editor.inputType and InputType.TYPE_MASK_VARIATION
        return variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
            variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
            variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD
    }

    private fun onBubblePressed() {
        when (mode) {
            BubblePhase.RECORDING -> stopRecording()
            BubblePhase.STOPPING -> Unit
            BubblePhase.TRANSCRIBING, BubblePhase.CLEANING -> cancelCurrentWork()
            BubblePhase.IDLE, BubblePhase.MESSAGE -> startRecording()
        }
    }

    private fun startRecording() {
        if (!bubbleAllowed()) {
            hideBubble()
            return
        }
        val recordingSession = bubbleDictation.start() ?: return
        mainHandler.removeCallbacks(clearMessage)
        restoreReady()
        val target = focusedEditable() ?: run {
            showMessage("Tap a text field first")
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            showMessage("Allow microphone in Murmur")
            return
        }
        val cleanup = try { settings.cleanupEndpointOrNull() } catch (error: Exception) {
            Diagnostics.warn("bubble", "cleanup settings are invalid", error)
            showMessage("Check cleanup settings")
            return
        }
        if (settings.useOnDeviceRecognition) {
            startOnDevice(recordingSession, target, cleanup)
            return
        }
        val endpoint = try {
            settings.activeEndpointOrNull()
        } catch (error: Exception) {
            Diagnostics.warn("bubble", "recognition settings are invalid", error)
            showMessage(describeFailure(error, "Check Murmur settings"))
            return
        }
        if (endpoint == null) {
            showMessage("Set a transcription endpoint")
            return
        }
        if (endpoint.uri.host.equals("openrouter.ai", ignoreCase = true) && endpoint.apiKey == null) {
            showMessage("Add your OpenRouter key")
            return
        }
        engine = endpoint.localModel?.name ?: endpoint.uri.host.orEmpty()
        beginTrace(recordingSession)
        val chunks = ChunkedTranscription(worker, TranscriptionClient(), endpoint)
        try {
            capture = PcmRecorder.start(this, cacheDir, settings.noiseSuppressionEnabled, chunkMinSeconds = chunks.minChunkSeconds, onChunk = { piece, _ ->
                if (recordingSession == session && chunked === chunks) chunks.add(piece) else piece.delete()
            }) { result ->
                val file = result.getOrNull()
                val next = if (file == null) BubblePhase.MESSAGE else BubblePhase.TRANSCRIBING
                if (!acceptCaptureResult(recordingSession, next)) {
                    chunks.cancel()
                    file?.delete()
                    return@start
                }
                if (file == null) {
                    chunks.cancel()
                    chunked = null
                    Diagnostics.warn("bubble", "recording failed", result.exceptionOrNull())
                    endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "recording failed")
                    renderMessage(result.exceptionOrNull()?.message ?: "Recording failed")
                    return@start
                }
                beginTranscription(cleanup, file, recordingSession, target, chunks)
            }
            chunked = chunks
            recordingStartedAt = SystemClock.elapsedRealtime()
            stoppedAt = 0L
            mainHandler.removeCallbacks(refreshTimer)
            mainHandler.post(refreshTimer)
            syncBubble()
            prepareWhileRecording(endpoint, cleanup)
        } catch (error: SecurityException) {
            Diagnostics.warn("bubble", "microphone access was denied", error)
            endTrace(recordingSession, SpanStatus.PERMISSION_DENIED, "microphone denied")
            showMessage("Microphone access was denied")
        } catch (error: Exception) {
            Diagnostics.error("bubble", "microphone could not start", error)
            endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "microphone failed")
            showMessage("Microphone could not start")
        }
    }

    private fun stopRecording() {
        if (!bubbleDictation.moveTo(session, BubblePhase.STOPPING)) return
        stoppedAt = SystemClock.elapsedRealtime()
        trace?.phase("transcribe")
        mainHandler.removeCallbacks(refreshTimer)
        renderBubble()
        if (onDeviceSession != null) {
            if (recordingEndedAt == 0L) recordingEndedAt = SystemClock.elapsedRealtime()
            onDeviceSession?.stop()
        } else capture?.stop()
    }

    private fun startOnDevice(recordingSession: Long, target: FocusTarget, cleanup: CleanupEndpoint?) {
        if (Build.VERSION.SDK_INT >= MlKitSpeech.MIN_SDK) MlKitSpeech.startLive(settings.speechLanguage)?.let { speech ->
            startMlKit(recordingSession, target, cleanup, speech)
            return
        }
        // the ml kit model may still be downloading or warming, so the next dictation can use it
        MlKitSpeech.prewarm(settings.speechLanguage)
        engine = "speech service"
        beginTrace(recordingSession)
        recordingStartedAt = SystemClock.elapsedRealtime()
        recordingEndedAt = 0L
        stoppedAt = 0L
        try {
            val recognizer = OnDeviceSpeechSession(this, settings.speechLanguage, onResult = { raw ->
                if (!acceptCaptureResult(recordingSession, BubblePhase.TRANSCRIBING)) return@OnDeviceSpeechSession
                onDeviceSession = null
                renderBubble()
                val durationMs = (recordingEndedAt.takeIf { it > 0L } ?: SystemClock.elapsedRealtime()) - recordingStartedAt
                requestTask = worker.submit {
                    processTranscript(raw, cleanup, recordingSession, target, durationMs, null)
                }
            }, onError = { code ->
                if (!acceptCaptureResult(recordingSession, BubblePhase.MESSAGE)) return@OnDeviceSpeechSession
                onDeviceSession = null
                Diagnostics.warn("bubble", "on-device recognition failed with code $code")
                val noSpeech = code == OnDeviceSpeechSession.NO_SPEECH || code == android.speech.SpeechRecognizer.ERROR_SPEECH_TIMEOUT
                if (noSpeech) endTrace(recordingSession, SpanStatus.NOT_FOUND, "no speech")
                else endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "recognition failed $code")
                renderMessage(if (noSpeech) "No speech heard" else "On-device recognition failed")
            }, onSpeechEnd = {
                if (recordingSession == session && recordingEndedAt == 0L) recordingEndedAt = SystemClock.elapsedRealtime()
            })
            onDeviceSession = recognizer
            recognizer.start()
            mainHandler.post(refreshTimer)
            syncBubble()
            prepareWhileRecording(null, cleanup)
        } catch (error: Exception) {
            Diagnostics.warn("bubble", "on-device recognition could not start", error)
            endTrace(recordingSession, SpanStatus.UNAVAILABLE, "recognition unavailable")
            onDeviceSession?.close()
            onDeviceSession = null
            showMessage("On-device recognition unavailable")
        }
    }

    // ml kit transcribes while murmur records, so stopping only waits for the last words
    @RequiresApi(MlKitSpeech.MIN_SDK)
    private fun startMlKit(recordingSession: Long, target: FocusTarget, cleanup: CleanupEndpoint?, speech: MlKitSpeech.LiveSession) {
        engine = speech.label
        beginTrace(recordingSession)
        try {
            capture = PcmRecorder.start(this, cacheDir, settings.noiseSuppressionEnabled, onPcm = speech::feed) { result ->
                val file = result.getOrNull()
                val durationMs = file?.let { ((it.length() - 44).coerceAtLeast(0) * 1000 / 32_000) } ?: 0L
                file?.delete()
                val next = if (file == null) BubblePhase.MESSAGE else BubblePhase.TRANSCRIBING
                if (!acceptCaptureResult(recordingSession, next)) {
                    speech.cancel()
                    return@start
                }
                if (file == null) {
                    speech.cancel()
                    liveSpeech = null
                    Diagnostics.warn("bubble", "recording failed", result.exceptionOrNull())
                    endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "recording failed")
                    renderMessage(result.exceptionOrNull()?.message ?: "Recording failed")
                    return@start
                }
                renderBubble()
                requestTask = worker.submit {
                    val raw = try {
                        speech.finish()
                    } catch (error: Exception) {
                        mainHandler.post {
                            if (liveSpeech === speech) liveSpeech = null
                            if (recordingSession == session && !destroyed) {
                                Diagnostics.warn("bubble", "ml kit dictation failed ${SystemClock.elapsedRealtime() - stoppedAt} ms after stopping", error)
                                endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "transcription failed")
                                showMessage("On-device recognition failed")
                            }
                        }
                        return@submit
                    }
                    mainHandler.post { if (liveSpeech === speech) liveSpeech = null }
                    if (raw.isBlank()) {
                        endTrace(recordingSession, SpanStatus.NOT_FOUND, "no speech")
                        mainHandler.post { if (recordingSession == session) showMessage("No speech heard") }
                        return@submit
                    }
                    processTranscript(raw, cleanup, recordingSession, target, durationMs, null)
                }
            }
            liveSpeech = speech
            recordingStartedAt = SystemClock.elapsedRealtime()
            stoppedAt = 0L
            mainHandler.removeCallbacks(refreshTimer)
            mainHandler.post(refreshTimer)
            syncBubble()
            prepareWhileRecording(null, cleanup)
        } catch (error: SecurityException) {
            speech.cancel()
            Diagnostics.warn("bubble", "microphone access was denied", error)
            endTrace(recordingSession, SpanStatus.PERMISSION_DENIED, "microphone denied")
            showMessage("Microphone access was denied")
        } catch (error: Exception) {
            speech.cancel()
            Diagnostics.error("bubble", "microphone could not start", error)
            endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "microphone failed")
            showMessage("Microphone could not start")
        }
    }

    private fun acceptCaptureResult(recordingSession: Long, next: BubblePhase): Boolean {
        if (recordingSession != session || destroyed) return false
        if (!bubbleAllowed() || activeEditorIsSensitive()) {
            syncBubble()
            return false
        }
        if (!bubbleDictation.moveTo(recordingSession, next)) return false
        capture = null
        mainHandler.removeCallbacks(refreshTimer)
        return true
    }

    private fun prepareWhileRecording(endpoint: TranscriptionEndpoint?, cleanup: CleanupEndpoint?) {
        runCatching {
            val model = endpoint?.localModel
            if (model != null) worker.submit { LocalWhisper.preload(model) }
            endpoint?.uri?.takeIf { model == null }?.let(TranscriptionClient::warmUp)
            cleanup?.uri?.let(CleanupClient::warmUp)
        }.onFailure { Diagnostics.warn("bubble", "could not prepare dictation", it) }
    }

    private fun beginTranscription(
        cleanup: CleanupEndpoint?,
        file: File,
        recordingSession: Long,
        target: FocusTarget,
        chunks: ChunkedTranscription,
    ) {
        val client = chunks.client
        val endpoint = chunks.endpoint
        request = client
        requestFile = file
        renderBubble()
        requestTask = worker.submit {
            try {
                val raw = if (chunks.started) chunks.finish(file) else client.transcribe(endpoint, file)
                val durationMs = ((file.length() - 44).coerceAtLeast(0) * 1000 / 32_000)
                processTranscript(raw, cleanup, recordingSession, target, durationMs, client)
            } catch (error: Exception) {
                mainHandler.post {
                    if (request === client && recordingSession == session && !destroyed) {
                        Diagnostics.warn("bubble", "dictation failed ${SystemClock.elapsedRealtime() - stoppedAt} ms after stopping", error)
                        endTrace(recordingSession, SpanStatus.INTERNAL_ERROR, "transcription failed")
                        showMessage(describeFailure(error, "Transcription failed"))
                    }
                }
            } finally {
                if (endpoint.localModel != null) LocalWhisper.releaseWhenIdle()
                file.delete()
                mainHandler.post {
                    if (request === client) {
                        chunked = null
                        request = null
                        cleanupRequest = null
                        requestTask = null
                        requestFile = null
                    }
                }
            }
        }
    }

    private fun processTranscript(
        raw: String, cleanup: CleanupEndpoint?, recordingSession: Long,
        target: FocusTarget, durationMs: Long, client: TranscriptionClient?,
    ) {
        if (recordingSession != session || (client != null && request !== client)) return
        val dictation = traceFor(recordingSession)
        dictation?.data("audio_ms", durationMs)
        dictation?.data("raw_chars", raw.length)
        val historyId = runCatching { history.add(raw, raw, durationMs) }
            .onFailure { Diagnostics.error("bubble", "could not save the dictation to history", it) }
            .getOrNull()
        settings.saveRawTranscript(raw, historyId)
        val cleaner = cleanup?.let { CleanupClient().also { cleanupRequest = it } }
        if (recordingSession != session || destroyed) {
            cleaner?.cancel()
            return
        }
        if (cleanup != null) {
            dictation?.phase("cleanup")
            dictation?.tag("cleanup_host", cleanup.uri.host.orEmpty())
            dictation?.tag("cleanup_model", cleanup.model)
        }
        if (cleaner != null) mainHandler.post {
            if (bubbleDictation.moveTo(recordingSession, BubblePhase.CLEANING)) renderBubble()
        }
        var cleanupFailure: String? = null
        val prepared = settings.prepareTranscript(raw)
        val cleaned = try { cleanup?.let { cleaner?.clean(it, prepared) } } catch (error: Exception) {
            cleanupFailure = "Last cleanup failed (${describeFailure(error, "unknown error")}), raw text was used."
            null
        }
        val transcript = cleaned ?: prepared
        dictation?.data("final_chars", transcript.length)
        if (cleanup != null) dictation?.tag("cleanup", if (cleaned == null) "failed" else "ok")
        mainHandler.post {
            if (destroyed || (client != null && request !== client)) return@post
            if (!bubbleDictation.moveTo(recordingSession, BubblePhase.MESSAGE)) return@post
            if (historyId != null) runCatching { history.updateDictation(historyId, transcript) }
                .onFailure { Diagnostics.error("bubble", "could not update the dictation in history", it) }
            settings.updateLatestTranscript(historyId, raw, transcript)
            if (cleaner != null) settings.lastCleanupFailure = cleanupFailure
            cleanupRequest = null
            if (client == null) requestTask = null
            val suffix = if (cleaner != null && cleaned == null) " · online cleanup failed" else ""
            dictation?.phase("insert")
            val inserted = insertAtCursor(target, transcript)
            dictation?.tag("target_app", target.editor.packageName.orEmpty())
            if (stoppedAt > 0L) {
                val readyMs = SystemClock.elapsedRealtime() - stoppedAt
                dictation?.data("ready_after_stop_ms", readyMs)
                Diagnostics.info("bubble", "dictation via $engine of ${durationMs / 1000.0}s ready " +
                    "$readyMs ms after stopping, ${if (inserted) "inserted" else "field changed"}")
            }
            dictation?.finish(SpanStatus.OK, if (inserted) "inserted" else "field changed")
            renderMessage((if (inserted) "Sent to field · saved" else "Saved in Murmur · field changed") + suffix)
        }
    }

    private fun insertAtCursor(target: FocusTarget, transcript: String): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !bubbleAllowed()) return false
        val current = focusedEditable() ?: return false
        if (current.node != target.node || current.editor != target.editor) return false
        val connection = inputMethod?.currentInputConnection ?: return false
        return try {
            val context = connection.getSurroundingText(1, 0, 0)
            val before = context?.text?.take(context.selectionStart.coerceAtLeast(0))?.lastOrNull()
            val leadingSpace = before?.isLetterOrDigit() == true && transcript.firstOrNull()?.isLetterOrDigit() == true
            connection.commitText(if (leadingSpace) " $transcript" else transcript, 1, null)
            true
        } catch (error: RuntimeException) {
            Diagnostics.warn("bubble", "inserting into ${target.editor.packageName} failed", error)
            false
        }
    }

    private fun beginTrace(recordingSession: Long) {
        trace?.finish(SpanStatus.CANCELLED, "replaced")
        trace = CrashReporting.dictation(recordingSession, engine)
    }

    // callbacks from an older dictation must not end the current one's trace
    private fun traceFor(recordingSession: Long) = trace?.takeIf { it.session == recordingSession }

    private fun endTrace(recordingSession: Long, status: SpanStatus, outcome: String) {
        traceFor(recordingSession)?.finish(status, outcome)
    }

    private fun cancelCurrentWork(updateBubble: Boolean = true) {
        bubbleDictation.cancel()
        trace?.finish(SpanStatus.CANCELLED, "cancelled")
        trace = null
        capture?.cancel()
        capture = null
        onDeviceSession?.close()
        onDeviceSession = null
        // only ever set on api 31 and up
        if (Build.VERSION.SDK_INT >= MlKitSpeech.MIN_SDK) liveSpeech?.cancel()
        liveSpeech = null
        request?.cancel()
        chunked?.cancel()
        chunked = null
        cleanupRequest?.cancel()
        requestTask?.cancel(true)
        requestFile?.delete()
        request = null
        cleanupRequest = null
        requestTask = null
        requestFile = null
        mainHandler.removeCallbacks(refreshTimer)
        mainHandler.removeCallbacks(clearMessage)
        if (updateBubble) syncBubble()
    }

    private fun showMessage(text: String) {
        if (bubbleDictation.moveTo(session, BubblePhase.MESSAGE)) renderMessage(text)
    }

    private fun renderMessage(text: String) {
        message = text
        syncBubble()
        mainHandler.removeCallbacks(clearMessage)
        mainHandler.postDelayed(clearMessage, 3_000)
    }

    private fun showBubble() {
        if (bubble == null) createBubble()
        val view = bubble ?: return
        if (!bubbleAttached) {
            val params = WindowManager.LayoutParams(
                WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
                PixelFormat.TRANSLUCENT,
            ).apply {
                gravity = Gravity.TOP or Gravity.START
            }
            try {
                windowManager.addView(view, params)
                bubbleParams = params
                bubbleAttached = true
                view.post { updateBubblePlacement() }
            } catch (error: WindowManager.BadTokenException) {
                Diagnostics.warn("bubble", "could not show the bubble", error)
                return
            } catch (error: SecurityException) {
                Diagnostics.warn("bubble", "could not show the bubble", error)
                return
            }
        } else {
            updateBubblePlacement()
        }
    }

    private fun hideBubble() {
        if (!bubbleAttached) return
        try {
            bubble?.let { windowManager.removeViewImmediate(it) }
        } catch (_: IllegalArgumentException) {
            // the system can remove an accessibility overlay before the service is destroyed
        }
        bubbleAttached = false
        bubbleParams = null
        bubbleTouchActive = false
        bubbleDragging = false
    }

    private data class BubbleBounds(val minX: Int, val maxX: Int, val minY: Int, val maxY: Int)

    private fun bubbleBounds(view: View): BubbleBounds {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return BubbleBounds(0, 0, 0, 0)
        val metrics = windowManager.currentWindowMetrics
        val screenWidth = metrics.bounds.width()
        val screenHeight = metrics.bounds.height()
        val topInset = metrics.windowInsets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars()).top
        val keyboard = windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
        val keyboardRect = Rect()
        keyboard?.getBoundsInScreen(keyboardRect)
        val keyboardTop = keyboardRect.top.takeIf { keyboard != null && it in 1 until screenHeight }
            ?: screenHeight - dp(72)
        val minX = dp(8)
        val minY = topInset + dp(8)
        return BubbleBounds(
            minX,
            (screenWidth - view.width - dp(8)).coerceAtLeast(minX),
            minY,
            (keyboardTop - view.height - dp(8)).coerceAtLeast(minY),
        )
    }

    private fun updateBubblePlacement() {
        if (!bubbleAttached || bubbleTouchActive) return
        val view = bubble ?: return
        val params = bubbleParams ?: return
        if (view.width == 0 || view.height == 0) return
        val bounds = bubbleBounds(view)
        val nextX = bounds.minX + ((bounds.maxX - bounds.minX) * settings.bubbleXFraction).roundToInt()
        val nextY = bounds.minY + ((bounds.maxY - bounds.minY) * settings.bubbleYFraction).roundToInt()
        if (params.x == nextX && params.y == nextY) return
        params.x = nextX
        params.y = nextY
        try {
            windowManager.updateViewLayout(view, params)
        } catch (_: IllegalArgumentException) {
            bubbleAttached = false
            bubbleParams = null
        }
    }

    private fun onBubbleTouch(view: View, event: MotionEvent): Boolean {
        val params = bubbleParams ?: return false
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                bubbleTouchActive = true
                bubbleDragging = false
                touchStartX = event.rawX
                touchStartY = event.rawY
                windowStartX = params.x
                windowStartY = params.y
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = event.rawX - touchStartX
                val dy = event.rawY - touchStartY
                val slop = ViewConfiguration.get(this).scaledTouchSlop
                if (!bubbleDragging && dx * dx + dy * dy > slop * slop) bubbleDragging = true
                if (bubbleDragging) {
                    val bounds = bubbleBounds(view)
                    params.x = (windowStartX + dx.roundToInt()).coerceIn(bounds.minX, bounds.maxX)
                    params.y = (windowStartY + dy.roundToInt()).coerceIn(bounds.minY, bounds.maxY)
                    windowManager.updateViewLayout(view, params)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                val moved = bubbleDragging
                if (moved) {
                    val bounds = bubbleBounds(view)
                    settings.bubbleXFraction = if (bounds.maxX == bounds.minX) 0f
                        else (params.x - bounds.minX).toFloat() / (bounds.maxX - bounds.minX)
                    settings.bubbleYFraction = if (bounds.maxY == bounds.minY) 0f
                        else (params.y - bounds.minY).toFloat() / (bounds.maxY - bounds.minY)
                }
                bubbleTouchActive = false
                bubbleDragging = false
                if (!moved && event.actionMasked == MotionEvent.ACTION_UP) view.performClick()
            }
        }
        return true
    }

    private fun createBubble() {
        val surface = GradientDrawable().apply {
            setColor(getColor(R.color.murmur_surface))
            cornerRadius = dp(28).toFloat()
            setStroke(dp(1), getColor(R.color.murmur_border))
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = surface
            elevation = dp(8).toFloat()
            setPadding(dp(4), dp(4), dp(4), dp(4))
            isClickable = true
            setOnClickListener { onBubblePressed() }
            setOnTouchListener { view, event -> onBubbleTouch(view, event) }
            addOnLayoutChangeListener { view, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
                if (right - left != oldRight - oldLeft || bottom - top != oldBottom - oldTop) {
                    view.post { updateBubblePlacement() }
                }
            }
        }
        bubbleIcon = ImageView(this).apply {
            setImageResource(R.drawable.ic_murmur_bubble)
            scaleType = ImageView.ScaleType.FIT_CENTER
        }
        displayedBubbleIcon = R.drawable.ic_murmur_bubble
        root.addView(bubbleIcon, LinearLayout.LayoutParams(dp(36), dp(36)))
        bubbleTitle = TextView(this).apply {
            textSize = 13f
            setTextColor(getColor(R.color.murmur_text))
            maxLines = 1
            maxWidth = dp(150)
            ellipsize = TextUtils.TruncateAt.END
            visibility = View.GONE
        }
        root.addView(bubbleTitle, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { marginStart = dp(8); marginEnd = dp(4) })
        cancelButton = TextView(this).apply {
            text = "×"
            textSize = 24f
            gravity = Gravity.CENTER
            setTextColor(getColor(R.color.murmur_text))
            contentDescription = "Cancel dictation"
            visibility = View.GONE
            setOnClickListener { cancelCurrentWork() }
        }
        root.addView(cancelButton, LinearLayout.LayoutParams(dp(40), dp(40)))
        bubble = root
    }

    private fun renderBubble() {
        val title: String?
        val icon: Int
        when (mode) {
            BubblePhase.IDLE -> {
                title = null
                icon = R.drawable.ic_murmur_bubble
            }
            BubblePhase.RECORDING -> {
                val elapsed = ((SystemClock.elapsedRealtime() - recordingStartedAt) / 1_000).coerceAtLeast(0)
                title = "%d:%02d  Done".format(elapsed / 60, elapsed % 60)
                icon = R.drawable.ic_murmur_bubble_recording
            }
            BubblePhase.STOPPING -> {
                title = "Finishing…"
                icon = R.drawable.ic_murmur_bubble_transcribing
            }
            BubblePhase.TRANSCRIBING -> {
                title = "Transcribing…"
                icon = R.drawable.ic_murmur_bubble_transcribing
            }
            BubblePhase.CLEANING -> {
                title = "Cleaning…"
                icon = R.drawable.ic_murmur_bubble_transcribing
            }
            BubblePhase.MESSAGE -> {
                title = message
                icon = R.drawable.ic_murmur_bubble
            }
        }
        bubbleTitle?.text = title
        bubbleTitle?.visibility = if (title == null) View.GONE else View.VISIBLE
        if (icon != displayedBubbleIcon) {
            bubbleIcon?.setImageResource(icon)
            displayedBubbleIcon = icon
        }
        val size = settings.bubbleSizeDp
        bubble?.minimumWidth = dp(size)
        bubble?.minimumHeight = dp(size)
        bubbleIcon?.layoutParams?.let { params ->
            params.width = dp(size - 8)
            params.height = dp(size - 8)
            bubbleIcon?.layoutParams = params
        }
        bubble?.alpha = settings.bubbleOpacityPercent / 100f
        cancelButton?.visibility = if (bubbleDictation.active) View.VISIBLE else View.GONE
        bubble?.contentDescription = when (mode) {
            BubblePhase.RECORDING -> "Murmur listening. Tap to finish dictation."
            BubblePhase.TRANSCRIBING -> "Murmur transcribing. Tap to cancel."
            BubblePhase.CLEANING -> "Murmur cleaning. Tap to cancel."
            BubblePhase.STOPPING -> "Murmur finishing recording."
            BubblePhase.MESSAGE -> "Murmur. $message"
            BubblePhase.IDLE -> "Murmur. Tap to speak."
        }
        bubble?.post { updateBubblePlacement() }
    }

    private fun dp(value: Int): Int = (resources.displayMetrics.density * value).toInt()

    private data class EditorIdentity(val packageName: String?, val fieldId: Int, val inputType: Int)
    private data class FocusTarget(val node: AccessibilityNodeInfo, val editor: EditorIdentity)
}
