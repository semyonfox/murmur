package dev.local.murmur.ui

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dev.local.murmur.DownloadableSpeechModel
import dev.local.murmur.LocalSpeechModels

@Composable
internal fun LocalModelSetup(model: AppModel, speechModel: DownloadableSpeechModel, onRecognition: () -> Unit) {
    val context = LocalContext.current
    var confirm by remember { mutableStateOf(false) }
    val download by LocalSpeechModels.downloadState.collectAsState()
    val supported = remember(context, speechModel) {
        LocalSpeechModels.cpuSupported && LocalSpeechModels.canRun(context, speechModel)
    }
    LaunchedEffect(download.activeId, download.message, speechModel) {
        if (download.activeId == null && LocalSpeechModels.isInstalled(context, speechModel)) model.refresh()
    }
    PaddedCard {
        Text("Dictate offline", style = MaterialTheme.typography.titleLarge)
        if (supported) {
            Text("Download a speech model once, then dictate offline. No account needed.",
                style = MaterialTheme.typography.bodyMedium)
            Text(speechModel.label, style = MaterialTheme.typography.titleMedium)
            if (download.activeId == speechModel.id) {
                LinearProgressIndicator(progress = { download.percent / 100f }, modifier = Modifier.fillMaxWidth())
                Text("Downloading · ${download.percent}%", style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { LocalSpeechModels.cancelDownload() }) { Text("Cancel download") }
            } else {
                if (download.modelId == speechModel.id) download.message?.let { Hint(it, Modifier.padding(0.dp)) }
                Button(onClick = { confirm = true }, enabled = download.activeId == null,
                    modifier = Modifier.fillMaxWidth()) { Text("Download") }
            }
        } else {
            Text(if (!LocalSpeechModels.cpuSupported) "This processor cannot run downloaded models."
                else "${speechModel.label} needs ${speechModel.minimumRamGb} GB of RAM.")
        }
        TextButton(onClick = onRecognition) { Text("Choose another model or service") }
    }
    if (confirm) ModelDownloadDialog(speechModel, onDismiss = { confirm = false })
}

@Composable
internal fun ModelDownloadDialog(speechModel: DownloadableSpeechModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val manager = context.getSystemService(ConnectivityManager::class.java)
    var mobile by remember(manager) {
        mutableStateOf(manager?.getNetworkCapabilities(manager.activeNetwork)
            ?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true)
    }
    DisposableEffect(manager) {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                mobile = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)
            }

            override fun onLost(network: Network) {
                mobile = false
            }
        }
        manager?.registerDefaultNetworkCallback(callback)
        onDispose { manager?.unregisterNetworkCallback(callback) }
    }
    ConfirmDialog(
        title = "Download ${speechModel.name}?",
        text = "${speechModel.downloadSize} from Hugging Face. Keep ${speechModel.storageNeeded} free for download and verification." +
            if (mobile) "\n\nYou’re using mobile data. Charges may apply." else "",
        confirm = if (mobile) "Download using data" else "Download",
        onConfirm = { LocalSpeechModels.startDownload(context, speechModel) },
        onDismiss = onDismiss,
    )
}
