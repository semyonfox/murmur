package dev.local.murmur

import android.content.Context
import io.sentry.Breadcrumb
import io.sentry.Sentry
import io.sentry.SentryLevel
import io.sentry.SentryOptions
import io.sentry.android.core.SentryAndroid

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
            // the org shares a small free span budget across every app
            options.tracesSampleRate = 0.02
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
