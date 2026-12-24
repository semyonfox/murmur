package dev.local.murmur.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.Locale

private const val MODEL_PICKER_ROWS = 60
private val SUGGESTED_MODEL_PROVIDERS = listOf("openai", "anthropic", "google", "qwen", "mistralai", "meta-llama", "deepseek", "x-ai")
// snapshots, previews and non-text variants stay reachable through search
private val MODEL_NOISE = listOf(
    ":free", ":batch", "preview", "exp", "vision", "image", "audio", "embed", "guard", "tts", "search", "coder", "math",
)

// big catalogues like OpenRouter list hundreds of niche models, so until the
// user searches only the current choice and mainstream providers are shown
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ModelPicker(models: List<String>, current: String, onDismiss: () -> Unit, onPick: (String) -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    val suggested = remember(models, current) {
        models.filter { model ->
            model == current || (SUGGESTED_MODEL_PROVIDERS.any { model.startsWith("$it/") } &&
                MODEL_NOISE.none { model.contains(it, ignoreCase = true) } && !Regex("""\d{4}""").containsMatchIn(model))
        }.sortedBy { if (it == current) 0 else 1 }.ifEmpty { models.take(MODEL_PICKER_ROWS) }
    }
    val terms = query.trim().lowercase(Locale.ROOT).split(' ').filter { it.isNotEmpty() }
    val matches = if (terms.isEmpty()) suggested else models.filter { model -> terms.all { model.lowercase(Locale.ROOT).contains(it) } }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = 16.dp).navigationBarsPadding()) {
            Text("Choose a cleanup model", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(bottom = 12.dp))
            OutlinedTextField(query, { query = it }, singleLine = true, leadingIcon = { Icon(Icons.Filled.Search, null) },
                placeholder = { Text("Search ${models.size} models") }, modifier = Modifier.fillMaxWidth())
            Hint(
                when {
                    terms.isEmpty() -> "Popular providers. Search to see all ${models.size}."
                    matches.isEmpty() -> "No matches. You can still type a model ID."
                    matches.size > MODEL_PICKER_ROWS -> "Showing $MODEL_PICKER_ROWS of ${matches.size}. Keep typing to narrow it down."
                    else -> "${matches.size} ${if (matches.size == 1) "match" else "matches"}"
                },
                Modifier.padding(vertical = 8.dp),
            )
            LazyColumn(Modifier.heightIn(max = 480.dp)) {
                items(matches.take(MODEL_PICKER_ROWS), key = { it }) { option ->
                    val provider = option.substringBefore('/', "")
                    ListItem(
                        headlineContent = { Text(option.substringAfter('/'), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = provider.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
                        leadingContent = { RadioButton(selected = option == current, onClick = null) },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                        modifier = Modifier.clickableRow { onPick(option) },
                    )
                }
            }
        }
    }
}
