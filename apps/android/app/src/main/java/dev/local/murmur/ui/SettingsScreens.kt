package dev.local.murmur.ui
import android.media.audiofx.NoiseSuppressor
import android.net.Uri
import android.provider.Settings
import android.util.JsonWriter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.local.murmur.cleanupVocabulary
import dev.local.murmur.AnonymousTelemetry
import dev.local.murmur.BuildConfig
import dev.local.murmur.LectureService
import dev.local.murmur.R
import java.io.OutputStreamWriter
import kotlinx.coroutines.launch

@Composable
internal fun SettingsScreen(model: AppModel, navigate: (Route) -> Unit) {
    val context = LocalContext.current
    val revision = model.revision
    val noiseAvailable = remember { NoiseSuppressor.isAvailable() }
    var noise by remember(revision) { mutableStateOf(model.settings.noiseSuppressionEnabled && noiseAvailable) }
    val chevron: @Composable () -> Unit = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null) }

    ScreenScaffold(title = "Settings") {
        item { SectionLabel("Speech") }
        item {
            GroupCard {
                GroupItem("Recognition", remember(revision) { model.recognitionSummary() },
                    leading = { Icon(painterResource(R.drawable.ic_microphone), null) }, trailing = chevron,
                    onClick = { navigate(Route.Page.RECOGNITION) })
                GroupDivider()
                GroupItem("Transcript cleanup", remember(revision) { model.cleanupSummary() },
                    leading = { Icon(painterResource(R.drawable.ic_document), null) }, trailing = chevron,
                    onClick = { navigate(Route.Page.CLEANUP) })
                GroupDivider()
                val words = remember(revision) { model.settings.dictionary.size }
                GroupItem("Words", if (words == 0) "Preferred spellings for names and terms" else "$words saved",
                    leading = { Icon(painterResource(R.drawable.ic_dictionary), null) }, trailing = chevron,
                    onClick = { navigate(Route.Page.WORDS) })
            }
        }
        item { Hint("Recognition receives audio. Cleanup receives transcript text only when you turn it on.") }
        item { SectionLabel("Input") }
        item {
            GroupCard {
                val bubble = remember(revision) { model.setup() }
                GroupItem("Voice bubble", when {
                    !bubble.bubbleSupported -> "Needs Android 13 or newer"
                    !bubble.bubbleEnabled -> "Not enabled"
                    bubble.voiceReady -> "On"
                    else -> "Enabled, currently off"
                }, leading = { Icon(painterResource(R.drawable.ic_keyboard), null) }, trailing = chevron,
                    onClick = { navigate(Route.Page.BUBBLE) })
                GroupDivider()
                GroupItem(
                    "Reduce background noise",
                    if (noiseAvailable) "Uses the phone's capture effect. It may alter quiet speech." else "Not available on this phone",
                    trailing = {
                        Switch(checked = noise, enabled = noiseAvailable, onCheckedChange = {
                            noise = it
                            model.settings.noiseSuppressionEnabled = it
                        })
                    },
                )
            }
        }
        item { SectionLabel("Data") }
        item {
            GroupCard {
                GroupItem("History and storage", retentionLabel(remember(revision) { model.settings.historyRetentionDays }),
                    trailing = chevron, onClick = { navigate(Route.Page.STORAGE) })
                GroupDivider()
                GroupItem("Stats and provider cost", "Weekly words, pace and OpenRouter usage",
                    trailing = chevron, onClick = { navigate(Route.Page.STATS) })
                GroupDivider()
                val configured = AnonymousTelemetry.configured()
                var telemetry by remember { mutableStateOf(configured && AnonymousTelemetry.enabled(context)) }
                val snackbar = LocalSnackbar.current
                GroupItem(
                    "Share anonymous usage and errors",
                    if (configured) "Screen counts and fixed error categories only. No recordings, transcripts, words or keys."
                    else "Not configured in this build. Nothing is sent.",
                    trailing = {
                        Switch(checked = telemetry, enabled = configured, onCheckedChange = { checked ->
                            if (AnonymousTelemetry.setEnabled(context, checked)) telemetry = checked
                            else {
                                telemetry = false
                                snackbar.showLater("Could not save reporting preference. Reporting stays off.")
                            }
                        })
                    },
                )
            }
        }
        item { SectionLabel("About") }
        item {
            GroupCard {
                GroupItem("Murmur ${BuildConfig.VERSION_NAME}", when (val update = model.update) {
                    is UpdateState.Available -> "Version ${update.update.versionName} is available"
                    is UpdateState.Ready -> "Update downloaded"
                    else -> "Updates and licences"
                }, trailing = chevron, onClick = { navigate(Route.Page.ABOUT) })
            }
        }
    }
}

private fun retentionLabel(days: Int) = when (days) {
    7, 30, 90 -> "Keep text for $days days"
    else -> "Keep text until you delete it"
}

@Composable
internal fun WordsScreen(model: AppModel, onBack: () -> Unit) {
    var revision by remember { mutableStateOf(0) }
    val terms = remember(revision) { model.settings.dictionary }
    val sent = remember(terms) { cleanupVocabulary(terms).toSet() }
    var input by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    fun add() {
        try {
            model.settings.addDictionaryTerm(input)
            input = ""
            error = null
            revision++
            model.refresh()
        } catch (failure: IllegalArgumentException) {
            error = failure.message
        }
    }
    ScreenScaffold(title = "Words", onBack = onBack) {
        item { Hint("Preferred spellings for names and unusual terms. Cleanup sends up to 100 terms and 4 KB of vocabulary per request.") }
        item {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it; error = null },
                label = { Text("Add a name or term") },
                singleLine = true,
                isError = error != null,
                supportingText = error?.let { { Text(it) } },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { add() }),
                trailingIcon = { IconButton(onClick = ::add, enabled = input.isNotBlank()) { Icon(Icons.Filled.Add, "Add word") } },
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (terms.size > 6) item {
            OutlinedTextField(
                value = query, onValueChange = { query = it }, singleLine = true,
                leadingIcon = { Icon(Icons.Filled.Search, null) },
                placeholder = { Text("Search ${terms.size} words") },
                modifier = Modifier.fillMaxWidth(),
            )
        }
        val matches = terms.filter { it.contains(query.trim(), ignoreCase = true) }
        if (terms.isEmpty()) item { Hint("No words saved yet.") }
        else if (matches.isEmpty()) item { Hint("No matching words.") }
        else item {
            GroupCard {
                matches.forEachIndexed { index, term ->
                    if (index > 0) GroupDivider()
                    GroupItem(term, if (term.trim() in sent) null else "Outside the cleanup vocabulary limit", trailing = {
                        IconButton(onClick = {
                            model.settings.removeDictionaryTerm(term)
                            revision++
                            model.refresh()
                        }) { Icon(Icons.Filled.Close, contentDescription = "Remove $term") }
                    })
                }
            }
        }
    }
}

@Composable
internal fun BubbleScreen(model: AppModel, onBack: () -> Unit) {
    val voice = rememberVoiceControls(model)
    val setup = remember(model.revision) { model.setup() }
    var restrictedHelp by rememberSaveable { mutableStateOf(false) }
    ScreenScaffold(title = "Voice bubble", onBack = onBack) {
        item {
            Hint("Keep your usual keyboard. The bubble appears beside ordinary text fields on Android 13 and newer. Drag it to move it and tap to dictate.")
        }
        item {
            GroupCard {
                GroupItem(
                    "Accessibility service",
                    when {
                        !setup.bubbleSupported -> "Available on Android 13 and newer"
                        setup.bubbleEnabled -> "Enabled"
                        else -> "Open Accessibility settings to enable"
                    },
                    trailing = if (setup.bubbleSupported && !setup.bubbleEnabled) {
                        { FilledTonalButton(onClick = voice.enableBubble) { Text("Enable") } }
                    } else null,
                )
                GroupDivider()
                GroupItem(
                    "Show the bubble",
                    if (setup.voiceReady) "On. A notification keeps the microphone service available." else "Off",
                    trailing = {
                        Switch(
                            checked = setup.voiceReady,
                            enabled = setup.bubbleSupported && setup.bubbleEnabled && !LectureService.isActive,
                            onCheckedChange = { if (it) voice.start() else voice.stop() },
                        )
                    },
                )
            }
        }
        item { Hint("The bubble stays above the keyboard and remembers where you leave it. It hides itself in password, number and phone fields.") }
        if (setup.bubbleSupported && !setup.bubbleEnabled) item {
            Hint("After Murmur updates itself, Android can turn the voice bubble off. Open Settings, Apps, Murmur, tap the three-dot menu, choose \"Allow restricted settings\", then switch Murmur voice bubble on again.")
        }
        item { TextButton(onClick = { restrictedHelp = true }) { Text("Voice bubble blocked or turned off?") } }
    }
    if (restrictedHelp) AlertDialog(
        onDismissRequest = { restrictedHelp = false },
        title = { Text("Allow restricted settings") },
        text = { Text("After Murmur updates itself, or on a first install, Android can turn the voice bubble off or block the switch. Open Settings, Apps, Murmur, tap the three-dot menu, and choose \"Allow restricted settings\". Then return to Accessibility and switch Murmur voice bubble on again.") },
        confirmButton = { TextButton(onClick = { restrictedHelp = false }) { Text("Close") } },
    )
}

@Composable
internal fun StorageScreen(model: AppModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val snackbar = LocalSnackbar.current
    var retention by remember { mutableStateOf(model.settings.historyRetentionDays) }
    var pending by remember { mutableStateOf<Int?>(null) }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        snackbar.showLater("Exporting history…")
        Thread {
            val result = runCatching {
                context.contentResolver.openOutputStream(uri)?.use { output ->
                    JsonWriter(OutputStreamWriter(output, Charsets.UTF_8)).use { writer -> model.history.writeExport(writer) }
                } ?: error("Could not open the selected file.")
            }
            snackbar.showLater(if (result.isSuccess) "Text history exported." else "Could not export history. Choose another location.")
        }.start()
    }
    ScreenScaffold(title = "History and storage", onBack = onBack) {
        item { SectionLabel("Keep text and lecture audio") }
        item {
            GroupCard {
                listOf(0 to "Until I delete it", 7 to "7 days", 30 to "30 days", 90 to "90 days").forEach { (days, label) ->
                    GroupItem(label, leading = { RadioButton(selected = retention == days, onClick = null) }, onClick = {
                        if (days == retention) return@GroupItem
                        if (days == 0) {
                            model.settings.historyRetentionDays = 0
                            retention = 0
                            model.refresh()
                        } else pending = days
                    })
                }
            }
        }
        item { Hint("Shorter periods delete older dictations and lectures now and after future recordings.") }
        item { SectionLabel("Export") }
        item {
            PaddedCard {
                Text("Export text history", style = MaterialTheme.typography.titleMedium)
                Hint("Saves raw and final text for dictations and lectures as an unencrypted JSON file. Audio is not included.", Modifier.padding(0.dp))
                FilledTonalButton(onClick = { exporter.launch("murmur-history.json") }) { Text("Export") }
            }
        }
    }
    pending?.let { days ->
        ConfirmDialog(
            title = "Keep text for $days days?",
            text = "Dictations and lectures older than $days days will be deleted from this phone now and after future recordings.",
            confirm = "Delete older entries",
            onConfirm = {
                model.settings.historyRetentionDays = days
                model.history.pruneOlderThan(days)
                if (model.settings.latestHistoryId?.let { !model.history.contains(it) } == true) model.settings.latestTranscript = null
                retention = days
                model.refresh()
            },
            onDismiss = { pending = null },
        )
    }
}
