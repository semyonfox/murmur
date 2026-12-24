package dev.local.murmur.ui

import android.media.AudioAttributes
import android.media.MediaPlayer
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import dev.local.murmur.LectureAudio
import dev.local.murmur.LectureTranscript
import dev.local.murmur.R
import kotlinx.coroutines.delay
import java.io.File

@Composable
internal fun PlayerCard(player: LecturePlayer) {
    val haptics = LocalHapticFeedback.current
    var dragging by remember { mutableStateOf(false) }
    var dragValue by remember { mutableFloatStateOf(0f) }
    PaddedCard {
        Slider(
            value = if (dragging) dragValue else player.position.toFloat(),
            onValueChange = { dragging = true; dragValue = it },
            onValueChangeFinished = { player.seekTo(dragValue.toLong()); dragging = false },
            valueRange = 0f..player.duration.coerceAtLeast(1).toFloat(),
        )
        Row(Modifier.fillMaxWidth()) {
            val labelStyle = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum")
            Text(LectureTranscript.clock(if (dragging) dragValue.toLong() else player.position.toLong()), style = labelStyle,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.weight(1f))
            Text(LectureTranscript.clock(player.duration.toLong()), style = labelStyle,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = { player.seekTo(player.position - 10_000L) }) {
                Icon(painterResource(R.drawable.ic_replay), contentDescription = "Back 10 seconds")
            }
            Spacer(Modifier.size(16.dp))
            FilledIconButton(
                onClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
                    if (player.playing) player.pause() else player.play()
                },
                modifier = Modifier.size(56.dp),
            ) {
                Icon(
                    painterResource(if (player.playing) R.drawable.ic_pause else R.drawable.ic_play),
                    contentDescription = if (player.playing) "Pause" else "Play",
                )
            }
            Spacer(Modifier.size(16.dp))
            IconButton(onClick = { player.seekTo(player.position + 10_000L) }) {
                Icon(painterResource(R.drawable.ic_replay), contentDescription = "Forward 10 seconds",
                    modifier = Modifier.graphicsLayer(scaleX = -1f))
            }
        }
    }
}

internal class LecturePlayer(private val media: MediaPlayer) {
    var playing by mutableStateOf(false)
        private set
    var position by mutableIntStateOf(0)
        private set
    val duration: Int = media.duration.coerceAtLeast(0)
    private var released = false

    fun play() {
        if (released) return
        if (position >= duration) media.seekTo(0)
        media.start()
        playing = true
    }

    fun pause() {
        if (released || !media.isPlaying) return
        media.pause()
        playing = false
    }

    fun seekTo(ms: Long) {
        if (released) return
        val target = ms.coerceIn(0, duration.toLong()).toInt()
        media.seekTo(target.toLong(), MediaPlayer.SEEK_CLOSEST)
        position = target
    }

    fun tick() {
        if (released) return
        position = media.currentPosition
        if (playing && !media.isPlaying) playing = false
    }

    fun release() {
        if (released) return
        released = true
        playing = false
        media.release()
    }
}

@Composable
internal fun rememberPlayer(file: File?): LecturePlayer? {
    val player = remember(file) {
        if (file == null || !file.exists() || file.length() <= 44) null else runCatching {
            LectureAudio.recoverRecording(file)
            val media = MediaPlayer()
            try {
                media.setAudioAttributes(AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                media.setDataSource(file.absolutePath)
                media.prepare()
                LecturePlayer(media).also { player -> media.setOnCompletionListener { player.tick() } }
            } catch (error: Exception) {
                media.release()
                throw error
            }
        }.getOrNull()
    }
    DisposableEffect(player) { onDispose { player?.release() } }
    LaunchedEffect(player, player?.playing) {
        while (player != null && player.playing) {
            player.tick()
            delay(200)
        }
        player?.tick()
    }
    return player
}
