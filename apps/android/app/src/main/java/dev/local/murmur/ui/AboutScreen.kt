package dev.local.murmur.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dev.local.murmur.BuildConfig
import dev.local.murmur.Diagnostics
import dev.local.murmur.LectureService
import dev.local.murmur.MurmurReadyService
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun AboutScreen(model: AppModel, onBack: () -> Unit) {
    val context = LocalContext.current
    var licence by rememberSaveable { mutableStateOf(false) }
    var askInstallPermission by remember { mutableStateOf(false) }
    val snackbar = LocalSnackbar.current
    val scope = rememberCoroutineScope()
    var logSize by remember { mutableLongStateOf(Diagnostics.sizeBytes()) }

    fun install(apk: File) {
        when {
            LectureService.isActive -> snackbar.showLater("Finish the lecture before installing.")
            !context.packageManager.canRequestPackageInstalls() -> askInstallPermission = true
            else -> {
                if (MurmurReadyService.isActive) MurmurReadyService.pauseForUpdate(context)
                val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.updates", apk)
                runCatching {
                    // still the documented way to hand a sideloaded apk to the system installer
                    @Suppress("DEPRECATION")
                    context.startActivity(Intent(Intent.ACTION_INSTALL_PACKAGE).apply {
                        data = uri
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    })
                }.onFailure { snackbar.showLater("Android could not open the installer.") }
            }
        }
    }

    ScreenScaffold(title = "About", onBack = onBack) {
        item {
            PaddedCard {
                Text("Murmur ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleLarge)
                val update = model.update
                Text(
                    when {
                        BuildConfig.UPDATE_MANIFEST_URL.isBlank() -> "Updates are not configured in this build."
                        update is UpdateState.Checking -> "Checking for updates…"
                        update is UpdateState.UpToDate -> "Murmur is up to date."
                        update is UpdateState.Available -> "Version ${update.update.versionName} is available (${update.update.sizeBytes / 1_000_000} MB). After an update, Android can turn the voice bubble off. If it does, open Settings, Apps, Murmur, tap the three-dot menu, choose \"Allow restricted settings\", then switch the bubble on again."
                        update is UpdateState.Downloading -> "Downloading update… ${update.percent}%"
                        update is UpdateState.Ready -> "Download verified. Android will ask you to confirm the update. If Android turns the voice bubble off afterwards, open Settings, Apps, Murmur, tap the three-dot menu, choose \"Allow restricted settings\", then switch the bubble on again."
                        update is UpdateState.Failed -> update.message
                        else -> "Check for a newer signed version."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (update is UpdateState.Downloading) LinearProgressIndicator(progress = { update.percent / 100f }, Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    when (update) {
                        is UpdateState.Available -> Button(onClick = { model.downloadUpdate(update.update, ::install) }) {
                            Text("Download update")
                        }
                        is UpdateState.Ready -> Button(onClick = { install(update.apk) }) { Text("Install update") }
                        is UpdateState.Failed -> Button(onClick = {
                            update.update?.let { model.downloadUpdate(it, ::install) } ?: model.checkForUpdates(automatic = false)
                        }) { Text(if (update.update != null) "Retry download" else "Try again") }
                        else -> FilledTonalButton(
                            onClick = { model.checkForUpdates(automatic = false) },
                            enabled = BuildConfig.UPDATE_MANIFEST_URL.isNotBlank() &&
                                update !is UpdateState.Checking && update !is UpdateState.Downloading,
                        ) { Text("Check for updates") }
                    }
                }
            }
        }
        item { SectionLabel("Diagnostics") }
        item {
            GroupCard {
                GroupItem(
                    "Share diagnostics log",
                    "Errors, crashes and timings from this phone, ${logSize / 1024} KB. No transcripts, audio or keys.",
                    onClick = {
                        scope.launch {
                            val file = withContext(Dispatchers.IO) { runCatching { Diagnostics.export(context) } }
                            file.onSuccess { shareLog(context, it) }
                                .onFailure { snackbar.showLater("Could not prepare the log.") }
                        }
                    },
                )
                GroupDivider()
                GroupItem("Clear diagnostics log", onClick = {
                    scope.launch {
                        withContext(Dispatchers.IO) { Diagnostics.clear() }
                        logSize = 0L
                        snackbar.showLater("Diagnostics log cleared.")
                    }
                })
            }
        }
        item {
            Hint(
                if (BuildConfig.SENTRY_DSN.isEmpty()) "The log stays on this phone unless you share it."
                else "This build also sends crashes, log lines and dictation timings to Sentry. Transcripts, audio and keys are never sent."
            )
        }
        item {
            GroupCard {
                GroupItem("Open-source licences", "whisper.cpp", onClick = { licence = true })
            }
        }
    }
    if (licence) {
        val notice = remember { context.assets.open("licenses/whisper.cpp.txt").bufferedReader().use { it.readText() } }
        AlertDialog(
            onDismissRequest = { licence = false },
            title = { Text("whisper.cpp licence") },
            text = { Text(notice, Modifier.verticalScroll(rememberScrollState())) },
            confirmButton = { TextButton(onClick = { licence = false }) { Text("Close") } },
        )
    }
    if (askInstallPermission) ConfirmDialog(
        title = "Allow Murmur to install updates",
        text = "Android needs your permission to install a downloaded Murmur APK. Return here and tap Install update afterwards.",
        confirm = "Open settings",
        onConfirm = {
            context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}")))
        },
        onDismiss = { askInstallPermission = false },
    )
}

private fun shareLog(context: Context, file: File) {
    val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_STREAM, uri)
        putExtra(Intent.EXTRA_SUBJECT, "Murmur diagnostics")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    context.startActivity(Intent.createChooser(send, "Share diagnostics log"))
}
