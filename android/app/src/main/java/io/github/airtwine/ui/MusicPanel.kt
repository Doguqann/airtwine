package io.github.airtwine.ui

import android.text.format.DateUtils
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.Shown
import kotlinx.coroutines.delay
import uniffi.airtwine_ffi.MediaAction

/** What plays on the computer, with its buttons. */
@Composable
fun MusicPanel(hub: Hub, shown: Shown) = Panel {
    val players = shown.playing.media.players
    var chosen by remember { mutableStateOf<String?>(null) }
    val player = players.find { it.id == chosen } ?: players.first()
    fun ask(action: MediaAction, value: Long = 0) = hub.command(shown, player.id, action, value)

    Column(Modifier.padding(14.dp), Arrangement.spacedBy(8.dp)) {
        if (players.size > 1) Pick(players.map { it.id to it.app }, player.id) { chosen = it }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
            val cover = shown.covers[player.coverId]
            Box(
                Modifier.size(52.dp).clip(RoundedCornerShape(Radius.button)).background(colors.raised), Alignment.Center,
            ) {
                if (cover != null) {
                    Image(cover.asImageBitmap(), null, Modifier.size(52.dp), contentScale = ContentScale.Crop)
                } else {
                    Icon(R.drawable.ic_music_notes, 22.dp)
                }
            }
            Column(Modifier.weight(1f).padding(start = 12.dp, end = 4.dp)) {
                Label(player.title.ifEmpty { player.app }, Type.row, lines = 1)
                Label(player.artist.ifEmpty { player.app }, Type.detail, color = colors.text2, lines = 1)
            }
            if (player.canPrevious) IconButton(R.drawable.ic_skip_back_fill, stringResource(R.string.previous)) { ask(MediaAction.PREVIOUS) }
            if (player.playing) {
                IconButton(R.drawable.ic_pause_fill, stringResource(R.string.pause), filled = true) { ask(MediaAction.PAUSE) }
            } else {
                IconButton(R.drawable.ic_play_fill, stringResource(R.string.play), filled = true) { ask(MediaAction.PLAY) }
            }
            if (player.canNext) IconButton(R.drawable.ic_skip_forward_fill, stringResource(R.string.next)) { ask(MediaAction.NEXT) }
        }
        if (player.duration > 0u) {
            var now by remember(shown.playing, player.id) { mutableLongStateOf(shown.playing.position(player)) }
            var held by remember { mutableStateOf<Float?>(null) }
            LaunchedEffect(shown.playing, player.id) {
                while (player.playing) {
                    delay(1000)
                    now = shown.playing.position(player)
                }
            }
            val whole = player.duration.toLong()
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Label(clock(held?.let { (it * whole).toLong() } ?: now), Type.detail, color = colors.text2)
                Slider(now.toFloat() / whole, stringResource(R.string.position), Modifier.weight(1f), player.canSeek, onMove = { held = it }) {
                    held = null
                    now = (it * whole).toLong()
                    ask(MediaAction.SEEK, now)
                }
                Label(clock(whole), Type.detail, color = colors.text2)
            }
        }
        shown.volume?.let { volume ->
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Icon(R.drawable.ic_speaker_high, 18.dp, colors.text2)
                Slider(volume / 100f, stringResource(R.string.volume), Modifier.weight(1f)) { ask(MediaAction.VOLUME, (it * 100).toLong()) }
            }
        }
    }
}

private fun clock(ms: Long) = DateUtils.formatElapsedTime(ms / 1000).removePrefix("0")

/** [onPick] hears where the finger was lifted, [onMove] where it is. */
@Composable
fun Slider(
    part: Float,
    description: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onMove: (Float) -> Unit = {},
    onPick: (Float) -> Unit,
) {
    var held by remember { mutableStateOf<Float?>(null) }
    val move by rememberUpdatedState(onMove)
    val pick by rememberUpdatedState(onPick)
    val at = (held ?: part).coerceIn(0f, 1f)
    Box(
        modifier.height(32.dp)
            .semantics {
                contentDescription = description
                progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f)
                if (enabled) setProgress { pick(it.coerceIn(0f, 1f)); true }
            }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                fun at(x: Float) = (x / size.width).coerceIn(0f, 1f).also { held = it; move(it) }
                awaitEachGesture {
                    val down = awaitFirstDown()
                    // Going up or down scrolls the page, a tap or a move to the side is meant for this.
                    val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume(); at(change.position.x) }
                    if (drag != null) {
                        horizontalDrag(drag.id) { it.consume(); at(it.position.x) }
                    } else if (currentEvent.changes.all { !it.pressed && !it.isConsumed }) {
                        at(down.position.x)
                    }
                    held?.let(pick)
                    held = null
                }
            },
        Alignment.CenterStart,
    ) {
        Box(Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)).background(colors.raisedHigh)) {
            Box(Modifier.fillMaxWidth(at).fillMaxHeight().background(colors.accent))
        }
        if (enabled) {
            // As wide as what is filled, with the handle at its end.
            Box(Modifier.fillMaxWidth(at.coerceAtLeast(.04f)), Alignment.CenterEnd) {
                Box(Modifier.size(15.dp).clip(RoundedCornerShape(5.dp)).background(colors.text))
            }
        }
    }
}
