package dev.local.murmur.ui

import android.net.ConnectivityManager
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dev.local.murmur.DownloadableSpeechModel
import dev.local.murmur.LocalSpeechModels
import kotlinx.coroutines.delay

@Composable
internal fun LocalModelSetup(model: AppModel, speechModel: DownloadableSpeechModel, onRecognition: () -> Unit) {
    val context = LocalContext.current
    var confirm by remember { mutableStateOf(false) }
    var poll by remember { mutableIntStateOf(0) }
    val downloading = LocalSpeechModels.downloadingId == speechModel.id
    val supported = LocalSpeechModels.cpuSupported && LocalSpeechModels.canRun(context, speechModel)
    val revision = model.revision + poll
    LaunchedEffect(revision) {
        if (LocalSpeechModels.downloadingId != null) {
            delay(500)
            poll++
            if (LocalSpeechModels.isInstalled(context, speechModel)) model.refresh()
        }
    }
    PaddedCard {
        Text("Your voice stays on this phone", style = MaterialTheme.typography.titleLarge)
        Text("Download a speech model once, then dictate and transcribe lectures offline. No account or API key needed.",
            style = MaterialTheme.typography.bodyMedium)
        Text(speechModel.label, style = MaterialTheme.typography.titleMedium)
        Hint(when {
            !LocalSpeechModels.cpuSupported -> "This processor cannot run Murmur's downloaded models. Choose the phone speech service, an online service or your own server."
            !supported -> "This model needs ${speechModel.minimumRamGb} GB RAM. Choose another recognition source for this phone."
            speechModel == LocalSpeechModels.starter -> "Suggested first download: the smallest model, with the lowest memory requirement. Larger models can improve accuracy. Older and entry-level phones may take longer than the recording to return text."
            else -> "Your selected model will run on this phone after download."
        }, Modifier.padding(0.dp))
        if (supported) {
            Text("${speechModel.downloadSize} download · keep ${speechModel.storageNeeded} free · ${speechModel.minimumRamGb} GB RAM needed",
                style = MaterialTheme.typography.bodySmall)
            Hint("Use Wi-Fi to avoid mobile-data charges. The download comes from Hugging Face. Audio is never sent there.", Modifier.padding(0.dp))
            if (downloading) {
                LinearProgressIndicator(progress = { LocalSpeechModels.downloadPercent / 100f }, modifier = Modifier.fillMaxWidth())
                Text("Downloading · ${LocalSpeechModels.downloadPercent}%", style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { LocalSpeechModels.cancelDownload() }) { Text("Cancel download") }
            } else {
                LocalSpeechModels.downloadMessage?.let { Hint(it, Modifier.padding(0.dp)) }
                Button(onClick = { confirm = true }, enabled = LocalSpeechModels.downloadingId == null,
                    modifier = Modifier.fillMaxWidth()) { Text("Download model") }
            }
        }
        TextButton(onClick = onRecognition) { Text("Choose another model or service") }
    }
    if (confirm) ModelDownloadDialog(speechModel, onDismiss = { confirm = false }, onStarted = { poll++; model.refresh() })
}

@Composable
internal fun ModelDownloadDialog(speechModel: DownloadableSpeechModel, onDismiss: () -> Unit, onStarted: () -> Unit) {
    val context = LocalContext.current
    val metered = context.getSystemService(ConnectivityManager::class.java)?.isActiveNetworkMetered != false
    ConfirmDialog(
        title = "Download ${speechModel.label}?",
        text = "${speechModel.downloadSize} from Hugging Face. Keep ${speechModel.storageNeeded} of storage free for download and verification. " +
            "Needs ${speechModel.minimumRamGb} GB RAM and a supported processor. Model weights have a separate licence.\n\n" +
            (if (metered) "This connection is metered and may use mobile data. Downloading can use your allowance or cost money. Use Wi-Fi if you prefer."
            else "If your connection switches to mobile data, this download can use your allowance or cost money. Use Wi-Fi if you prefer.") +
            "\n\nSpeech recognition runs on this phone. A failed download or transcription never switches to an online service.",
        confirm = if (metered) "Download using data" else "Download",
        onConfirm = { LocalSpeechModels.startDownload(context, speechModel); onStarted() },
        onDismiss = onDismiss,
    )
}
