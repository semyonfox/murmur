package dev.local.murmur.ui
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import dev.local.murmur.Diagnostics
import dev.local.murmur.LectureExport
import dev.local.murmur.LectureRecord
import dev.local.murmur.LectureService
import dev.local.murmur.LectureTranscript
import dev.local.murmur.R
import dev.local.murmur.TranscriptSegment
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.text.DateFormat
import java.util.Date

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LectureDetailScreen(model: AppModel, id: Long, onBack: () -> Unit, onOpenRecognition: () -> Unit) {
    val context = LocalContext.current
    val snackbar = LocalSnackbar.current
    val state by LectureService.state.collectAsState()
    var expired by remember(id) { mutableStateOf(false) }
    val record = remember(model.revision, id, state.transcribingId, state.part, state.queuedIds, state.message, expired) {
        if (expired) null else runCatching { model.history.lecture(id) }.getOrNull()
    }
    LaunchedEffect(id, record?.timestamp, model.revision) {
        val timestamp = record?.timestamp ?: return@LaunchedEffect
        while (true) {
            val remaining = model.history.lectureRetentionRemainingMs(timestamp) ?: break
            if (remaining <= 0) {
                expired = true
                break
            }
            delay(remaining.coerceAtMost(60_000))
        }
    }
    LaunchedEffect(id, record == null) { if (record == null) onBack() }
    if (record == null) return

    val active = state.isActive(id)
    val file = remember(record.fileName) { runCatching { model.history.lectureFile(record.fileName) }.getOrNull() }
    val scope = rememberCoroutineScope()
    var exporting by remember { mutableStateOf(false) }
    val stamped = record.finalText.ifBlank { record.raw }.trim()

    // exports run off the main thread, one at a time, and report through the snackbar
    fun export(done: String, work: suspend (LectureRecord) -> Unit) {
        if (exporting) return
        exporting = true
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    val current = model.history.lecture(id) ?: error("Lecture is no longer available.")
                    work(current)
                }
            }
                .onSuccess { if (done.isNotEmpty()) snackbar.showLater(done) }
                .onFailure {
                    Diagnostics.error("lecture", "export failed", it)
                    snackbar.showLater(it.message ?: "Export failed.")
                }
            exporting = false
        }
    }
    val audioFile = file.takeUnless { state.recordingId == id }
    val player = rememberPlayer(audioFile)
    val durationMs = player?.duration?.toLong() ?: record.durationMs
    val saveAudio = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("audio/mp4")) { uri: Uri? ->
        if (uri != null) export("Audio saved.") { current ->
            val source = model.history.lectureFile(current.fileName)
            val encoded = encodedAudio(context, source, current.title)
            try {
                copyToUri(context, encoded, uri)
            } finally {
                encoded.delete()
                encoded.parentFile?.delete()
            }
        }
    }
    val saveText = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri: Uri? ->
        if (uri != null) export("Transcript saved.") { current ->
            writeToUri(context, uri, current.finalText.ifBlank { current.raw }.trim() + "\n")
        }
    }
    val saveSubtitles = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-subrip")) { uri: Uri? ->
        if (uri != null) export("Subtitles saved.") { current ->
            val transcript = current.finalText.ifBlank { current.raw }.trim()
            writeToUri(context, uri, LectureExport.srt(transcript, durationMs))
        }
    }
    var showRaw by rememberSaveable { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var renaming by rememberSaveable { mutableStateOf(false) }
    var confirmRetry by rememberSaveable { mutableStateOf(false) }
    var confirmDelete by rememberSaveable { mutableStateOf(false) }
    val hasCleaned = record.finalText.isNotBlank() && record.finalText != record.raw
    val text = if (showRaw || record.finalText.isBlank()) record.raw else record.finalText
    val segments = remember(text) { LectureTranscript.parse(text) }
    val failed = !active && record.status != "done"

    ScreenScaffold(
        title = record.title,
        onBack = onBack,
        actions = {
            IconButton(onClick = { renaming = true }) { Icon(Icons.Filled.Edit, contentDescription = "Rename") }
            IconButton(onClick = { menu = true }) { Icon(Icons.Filled.MoreVert, contentDescription = "More options") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                val plain = LectureTranscript.plain(record.finalText.ifBlank { record.raw })
                DropdownMenuItem(
                    text = { Text("Copy text") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_copy), null) },
                    enabled = plain.isNotBlank(),
                    onClick = {
                        menu = false
                        export("Transcript copied.") { current ->
                            val text = LectureTranscript.plain(current.finalText.ifBlank { current.raw })
                            withContext(Dispatchers.Main) { copyText(context, "Murmur lecture", text) }
                        }
                    },
                )
                DropdownMenuItem(
                    text = { Text("Share text") },
                    leadingIcon = { Icon(Icons.Filled.Share, null) },
                    enabled = plain.isNotBlank(),
                    onClick = {
                        menu = false
                        export("") { current ->
                            val text = LectureTranscript.plain(current.finalText.ifBlank { current.raw })
                            withContext(Dispatchers.Main) { shareText(context, current.title, text) }
                        }
                    },
                )
                DropdownMenuItem(
                    text = { Text("Share audio") },
                    leadingIcon = { Icon(Icons.Filled.Share, null) },
                    enabled = file?.exists() == true && !exporting,
                    onClick = {
                        menu = false
                        export("") { current ->
                            val source = model.history.lectureFile(current.fileName)
                            val m4a = encodedAudio(context, source, current.title)
                            withContext(Dispatchers.Main) { shareAudio(context, m4a) }
                        }
                    },
                )
                DropdownMenuItem(
                    text = { Text("Save audio (M4A)") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_download), null) },
                    enabled = file?.exists() == true && !exporting,
                    onClick = { menu = false; saveAudio.launch(LectureExport.fileName(record.title, "m4a")) },
                )
                DropdownMenuItem(
                    text = { Text("Save transcript (TXT)") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_download), null) },
                    enabled = stamped.isNotBlank() && !exporting,
                    onClick = { menu = false; saveText.launch(LectureExport.fileName(record.title, "txt")) },
                )
                DropdownMenuItem(
                    text = { Text("Save subtitles (SRT)") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_download), null) },
                    enabled = stamped.isNotBlank() && !exporting,
                    onClick = { menu = false; saveSubtitles.launch(LectureExport.fileName(record.title, "srt")) },
                )
                DropdownMenuItem(
                    text = { Text("Transcribe again") },
                    leadingIcon = { Icon(Icons.Filled.Refresh, null) },
                    enabled = !active,
                    onClick = { menu = false; confirmRetry = true },
                )
                DropdownMenuItem(
                    text = { Text("Delete") },
                    leadingIcon = { Icon(Icons.Filled.Delete, null) },
                    enabled = !active,
                    onClick = { menu = false; confirmDelete = true },
                )
            }
        },
    ) {
        item(key = "meta") {
            Text(
                listOfNotNull(
                    DateFormat.getDateTimeInstance(DateFormat.LONG, DateFormat.SHORT).format(Date(record.timestamp)),
                    durationMs.takeIf { it > 0 }?.let(::durationLabel),
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
        if (player != null) item(key = "player") { PlayerCard(player) }
        if (state.transcribingId == id || (id in state.queuedIds && state.recordingId != id)) item(key = "progress") {
            PaddedCard {
                val transcribing = state.transcribingId == id
                Text(
                    if (transcribing) transcribingLabel(state) else "Waiting for other lectures to finish",
                    style = MaterialTheme.typography.titleSmall,
                )
                if (transcribing && state.parts > 0) LinearProgressIndicator(progress = { state.part.toFloat() / state.parts }, Modifier.fillMaxWidth())
                else LinearProgressIndicator(Modifier.fillMaxWidth())
                Hint("Text appears below as each part finishes. You can leave this screen.")
            }
        }
        if (failed) item(key = "failed") {
            PaddedCard {
                Text(
                    if (record.status == "failed") "Transcription did not finish" else "This lecture was interrupted",
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.error,
                )
                Hint("The audio and any text so far are kept. Transcribing again replaces the text once new parts arrive.")
                Button(onClick = { confirmRetry = true }, enabled = !active) { Text("Transcribe again") }
            }
        }
        if (hasCleaned) item(key = "toggle") {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                SegmentedButton(selected = !showRaw, onClick = { showRaw = false },
                    shape = SegmentedButtonDefaults.itemShape(0, 2)) { Text("Cleaned") }
                SegmentedButton(selected = showRaw, onClick = { showRaw = true },
                    shape = SegmentedButtonDefaults.itemShape(1, 2)) { Text("Raw") }
            }
        }
        if (segments.isEmpty() && !active) item(key = "none") {
            Hint(if (failed) "No text yet." else "No speech was found in this recording.")
        }
        itemsIndexed(segments, key = { index, _ -> "segment-$index" }) { index, segment ->
            val next = segments.getOrNull(index + 1)?.startMs
            val current = player != null && segment.startMs != null && player.position >= segment.startMs &&
                (next == null || player.position < next) && (player.playing || player.position > 0)
            SegmentRow(segment, current, onSeek = player?.let { p -> { ms: Long -> p.seekTo(ms); p.play() } })
        }
    }

    if (renaming) RenameDialog(record.title, onDismiss = { renaming = false }) { title ->
        runCatching { model.history.renameLecture(id, title) }
            .onSuccess { renaming = false; model.refresh() }
            .onFailure { snackbar.showLater(it.message ?: "Could not rename.") }
    }
    if (confirmRetry) {
        val saved = model.settings.speechLanguage
        var language by rememberSaveable { mutableStateOf(saved) }
        AlertDialog(
            onDismissRequest = { confirmRetry = false },
            title = { Text("Transcribe again?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Murmur sends this audio to your selected model or endpoint again. An online endpoint may charge for the new requests. The current text stays until new text arrives.")
                    Text("Language for this lecture", style = MaterialTheme.typography.labelLarge)
                    LanguagePicker(language, onChange = { language = it }, modifier = Modifier.fillMaxWidth())
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmRetry = false
                    val issue = model.recognitionIssue(forSavedAudio = true)
                    if (issue != null) {
                        snackbar.showLater(issue)
                        onOpenRecognition()
                    } else runCatching { LectureService.retry(context, id, language.takeIf { it != saved }) }
                        .onFailure { snackbar.showLater(it.message ?: "Could not start transcription.") }
                }) { Text("Transcribe") }
            },
            dismissButton = { TextButton(onClick = { confirmRetry = false }) { Text("Cancel") } },
        )
    }
    if (confirmDelete) ConfirmDialog(
        title = "Delete lecture?",
        text = "This removes the audio, raw transcript and cleaned transcript from this phone.",
        confirm = "Delete",
        onConfirm = {
            runCatching { model.history.deleteLecture(id) }
                .onSuccess {
                    model.refresh()
                    onBack()
                }
                .onFailure { snackbar.showLater(it.message ?: "Could not delete the lecture.") }
        },
        onDismiss = { confirmDelete = false },
    )
}

@Composable
private fun SegmentRow(segment: TranscriptSegment, current: Boolean, onSeek: ((Long) -> Unit)?) {
    val haptics = LocalHapticFeedback.current
    val background by animateColorAsState(
        if (current) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, label = "segment",
    )
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(background).padding(horizontal = 8.dp, vertical = 4.dp),
    ) {
        segment.startMs?.let { start ->
            TextButton(
                onClick = { haptics.performHapticFeedback(HapticFeedbackType.SegmentTick); onSeek?.invoke(start) },
                enabled = onSeek != null,
                contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp),
            ) {
                Icon(painterResource(R.drawable.ic_play), contentDescription = null, Modifier.size(16.dp))
                Spacer(Modifier.size(4.dp))
                Text(LectureTranscript.clock(start), style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"))
            }
        }
        SelectionContainer {
            Text(segment.text, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp))
        }
    }
}

@Composable
private fun RenameDialog(current: String, onDismiss: () -> Unit, onSave: (String) -> Unit) {
    var value by rememberSaveable { mutableStateOf(current) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Rename lecture") },
        text = { OutlinedTextField(value = value, onValueChange = { value = it }, singleLine = true, label = { Text("Title") }) },
        confirmButton = { TextButton(onClick = { onSave(value) }, enabled = value.isNotBlank()) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
