package dev.local.murmur.ui

import android.view.KeyEvent
import android.view.Window
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AppSheet(onDismissRequest: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val bodyScroll = remember {
        object : NestedScrollConnection {
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) = available
            override suspend fun onPostFling(consumed: Velocity, available: Velocity) = available
        }
    }
    ModalBottomSheet(
        onDismissRequest = onDismissRequest,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        dragHandle = {
            Box(Modifier.fillMaxWidth().height(48.dp), contentAlignment = Alignment.Center) {
                BottomSheetDefaults.DragHandle()
            }
        },
    ) {
        val view = LocalView.current
        val dismiss by rememberUpdatedState(onDismissRequest)
        DisposableEffect(view) {
            // the sheet dialog omits Escape handling supplied by regular dialogs
            val window = checkNotNull((view.parent as? DialogWindowProvider)?.window)
            val previous = checkNotNull(window.callback)
            val callback = object : Window.Callback by previous {
                private var escapePressed = false

                override fun dispatchKeyEvent(event: KeyEvent): Boolean {
                    if (event.keyCode != KeyEvent.KEYCODE_ESCAPE) return previous.dispatchKeyEvent(event)
                    when (event.action) {
                        KeyEvent.ACTION_DOWN -> if (event.repeatCount == 0) escapePressed = true
                        KeyEvent.ACTION_UP -> {
                            val shouldDismiss = escapePressed && !event.isCanceled
                            escapePressed = false
                            if (shouldDismiss) dismiss()
                        }
                        else -> return previous.dispatchKeyEvent(event)
                    }
                    return true
                }
            }
            window.callback = callback
            onDispose { if (window.callback === callback) window.callback = previous }
        }
        Column(
            Modifier.nestedScroll(bodyScroll).pointerInput(Unit) {
                // let child controls claim a drag before stopping unused movement at the body
                detectVerticalDragGestures { change, _ -> change.consume() }
            },
            content = content,
        )
    }
}

@Composable
internal fun SheetDialog(
    onDismissRequest: () -> Unit,
    title: @Composable () -> Unit,
    text: @Composable () -> Unit,
    confirmButton: @Composable () -> Unit,
    dismissButton: (@Composable () -> Unit)? = null,
) {
    AppSheet(onDismissRequest) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)) {
            CompositionLocalProvider(
                LocalTextStyle provides MaterialTheme.typography.titleLarge,
            ) { Box(Modifier.semantics { heading() }) { title() } }
            text()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                dismissButton?.invoke()
                confirmButton()
            }
        }
    }
}

@Composable
internal fun SheetMenu(expanded: Boolean, onDismissRequest: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    if (expanded) AppSheet(onDismissRequest) {
        Column(Modifier.fillMaxWidth().heightIn(max = 480.dp).verticalScroll(rememberScrollState()), content = content)
        TextButton(onClick = onDismissRequest, modifier = Modifier.align(Alignment.End).padding(horizontal = 16.dp)) { Text("Close") }
    }
}
