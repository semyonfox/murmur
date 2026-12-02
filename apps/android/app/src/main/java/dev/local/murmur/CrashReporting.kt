package dev.local.murmur

import android.content.Context
import io.sentry.Breadcrumb
import io.sentry.ISpan
import io.sentry.ITransaction
import io.sentry.Sentry
import io.sentry.SentryAttribute
import io.sentry.SentryAttributes
import io.sentry.SentryLevel
import io.sentry.SentryLogLevel
import io.sentry.SentryOptions
import io.sentry.SpanStatus
import io.sentry.TransactionOptions
import io.sentry.android.core.SentryAndroid
import io.sentry.logger.SentryLogParameters

// sends crashes, anrs, native crashes and diagnostics errors to sentry, but only from
// builds made with murmurSentryDsn. it follows the diagnostics rules: no transcripts,
// audio, keys, url queries or screenshots, and exception text gets the same scrubbing
internal object CrashReporting {
    @Volatile private var enabled = false

    fun install(context: Context) {
        if (BuildConfig.SENTRY_DSN.isEmpty() || enabled) return
        SentryAndroid.init(context) { options ->
            options.dsn = BuildConfig.SENTRY_DSN
            options.environment = if (BuildConfig.DEBUG) "debug" else "production"
            options.release = "${BuildConfig.APPLICATION_ID}@${BuildConfig.VERSION_NAME}+${BuildConfig.VERSION_CODE}"
            options.tracesSampleRate = BuildConfig.SENTRY_TRACE_RATE
            // the diagnostics lines, which never hold transcripts, keys or url queries
            options.logs.isEnabled = true
            options.isSendDefaultPii = false
            options.isAttachScreenshot = false
            options.isAttachViewHierarchy = false
            options.sessionReplay.sessionSampleRate = 0.0
            options.sessionReplay.onErrorSampleRate = 0.0
            options.beforeSend = SentryOptions.BeforeSendCallback { event, _ ->
                event.exceptions?.forEach { it.value = Diagnostics.scrub(it.type == "JSONException", it.value) }
                event
            }
        }
        enabled = true
    }

    fun breadcrumb(level: Char, tag: String, message: String) {
        if (!enabled) return
        Sentry.addBreadcrumb(Breadcrumb().apply {
            category = tag
            this.message = message
            this.level = if (level == 'W') SentryLevel.WARNING else SentryLevel.INFO
        })
    }

    fun log(level: Char, tag: String, message: String, error: String?) {
        if (!enabled) return
        val severity = when (level) {
            'E' -> SentryLogLevel.ERROR
            'W' -> SentryLogLevel.WARN
            else -> SentryLogLevel.INFO
        }
        val text = if (error == null) message else "$message | $error"
        Sentry.logger().log(severity, SentryLogParameters.create(SentryAttributes.of(SentryAttribute.stringAttribute("area", tag))), text)
    }

    fun dictation(session: Long, engine: String): DictationTrace? =
        if (enabled) DictationTrace(session, engine) else null

    fun error(tag: String, message: String, error: Throwable?) {
        if (!enabled) return
        if (error == null) {
            Sentry.captureMessage("$tag: $message", SentryLevel.ERROR)
        } else {
            Sentry.captureException(error) { scope ->
                scope.setTag("area", tag)
                scope.setExtra("diagnostics", message)
            }
        }
    }

    // android ends murmur in ways no crash handler sees, like miui killing it on lock
    fun processExit(reason: String, importance: Int) {
        if (!enabled) return
        Sentry.captureMessage("previous run ended: $reason", SentryLevel.WARNING) { scope ->
            scope.setTag("exit_reason", reason)
            scope.setTag("exit_importance", importance.toString())
            scope.fingerprint = listOf("process-exit", reason)
        }
    }
}

// one bubble dictation as a sentry transaction, with a span per phase. it is bound to
// the scope, so diagnostics logs and errors during it link to the trace. text stays out,
// only lengths and timings go in
internal class DictationTrace(val session: Long, engine: String) {
    private val transaction: ITransaction = Sentry.startTransaction("dictation", "dictation",
        TransactionOptions().apply { isBindToScope = true })
    private var phase: ISpan? = null

    init {
        transaction.setTag("engine", engine)
        phase = transaction.startChild("dictation.record", "record")
    }

    @Synchronized fun phase(name: String) {
        if (transaction.isFinished) return
        phase?.finish(SpanStatus.OK)
        phase = transaction.startChild("dictation.$name", name)
    }

    @Synchronized fun tag(key: String, value: String) { if (!transaction.isFinished) transaction.setTag(key, value) }

    @Synchronized fun data(key: String, value: Any) { if (!transaction.isFinished) transaction.setData(key, value) }

    @Synchronized fun finish(status: SpanStatus, reason: String? = null) {
        if (transaction.isFinished) return
        reason?.let { transaction.setTag("outcome", it) }
        phase?.finish(status)
        transaction.finish(status)
    }
}
