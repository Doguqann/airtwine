package io.github.airtwine.ui

import android.text.format.DateUtils
import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.airtwine.Aim
import io.github.airtwine.Hub
import io.github.airtwine.Keys
import io.github.airtwine.R
import io.github.airtwine.State
import io.github.airtwine.buzz
import kotlinx.coroutines.delay

private const val MINUTE = 60_000L
private val LENGTHS = listOf(0, 5, 10, 15, 20, 30, 45, 60)

@Composable
fun SlidesScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val remote = rememberRemote(hub, computer)
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val slides = state.slides?.takeIf { it.computer == computer.id }
    /** When the clock started, 0 while it does not run. */
    var since by rememberSaveable { mutableLongStateOf(0) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var choosing by remember { mutableStateOf(false) }
    val length = state.settings.talkMinutes * MINUTE
    StayAwake()

    fun step(next: Boolean) {
        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
        if (since == 0L) since = System.currentTimeMillis()
        remote.press(if (next) Keys.PAGE_DOWN else Keys.PAGE_UP)
    }

    DisposableEffect(remote) {
        hub.volumeKeys = { step(next = !it) }
        onDispose { hub.volumeKeys = null }
    }
    LaunchedEffect(since, length) {
        if (since == 0L) return@LaunchedEffect
        while (true) {
            val before = now - since
            now = System.currentTimeMillis()
            val gone = now - since
            fun passed(mark: Long) = mark > 0 && before < mark && gone >= mark
            if (length > 0) {
                if (passed(length)) buzz(context, long = true) else if (passed(length - MINUTE)) buzz(context, long = false)
            }
            delay(1000 - gone % 1000)
        }
    }

    Page(stringResource(R.string.slides), onClose, {
        val gone = if (since == 0L) 0 else (now - since).coerceAtLeast(0)
        val late = length in 1..gone
        Label(
            DateUtils.formatElapsedTime(gone / 1000).removePrefix("0") + if (length > 0) " / ${state.settings.talkMinutes}:00" else "",
            Type.heading, Modifier.clip(RoundedCornerShape(Radius.button)).clickable(role = Role.Button) { choosing = true }.padding(12.dp, 10.dp),
            color = if (late) colors.accentText else colors.text2,
        )
    }) {
        Box(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 10.dp)) {
            Column(Modifier.fillMaxSize(), Arrangement.spacedBy(8.dp)) {
                if (slides != null && slides.on) {
                    Column(
                        Modifier.weight(1f).fillMaxWidth().clip(RoundedCornerShape(Radius.panel)).background(colors.panel)
                            .verticalScroll(rememberScrollState()).padding(18.dp, 14.dp),
                        Arrangement.spacedBy(6.dp),
                    ) {
                        Label(stringResource(R.string.slide_of, slides.number, slides.count), Type.heading, color = colors.text2)
                        Label(slides.notes.ifEmpty { stringResource(R.string.no_notes) }, Type.row, color = if (slides.notes.isEmpty()) colors.text3 else colors.text)
                    }
                }
                Row(Modifier.weight(1.2f).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                    Big(R.drawable.ic_caret_left, stringResource(R.string.slide_back), Modifier.weight(1f)) { step(next = false) }
                    Big(R.drawable.ic_caret_right, stringResource(R.string.slide_next), Modifier.weight(2f)) { step(next = true) }
                }
            }
            Obstacle(remote, computer)
        }
        if (remember { Aim.works(context) }) {
            val aim = remember(remote) { Aim(context) { x, y -> remote.point(x, y) } }
            var pointing by remember { mutableStateOf(false) }
            DisposableEffect(aim) { onDispose { aim.stop() } }
            HoldKey(stringResource(R.string.laser), Modifier.padding(horizontal = 10.dp).fillMaxWidth().height(64.dp), on = pointing) { on ->
                pointing = on
                if (on) {
                    remote.point(0f, 0f)
                    aim.start()
                } else {
                    aim.stop()
                    remote.pointEnd()
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), Arrangement.spacedBy(8.dp)) {
            Quick(R.drawable.ic_monitor_play, stringResource(R.string.slides_start)) {
                since = System.currentTimeMillis()
                remote.press(Keys.F5)
            }
            Quick(R.drawable.ic_eye_slash, stringResource(R.string.slides_dark)) { remote.press(Keys.B) }
            Quick(R.drawable.ic_stop_fill, stringResource(R.string.slides_end)) {
                since = 0
                remote.press(Keys.ESCAPE)
            }
        }
    }
    if (choosing) Sheet({ choosing = false }) {
        Column(Modifier.padding(bottom = 10.dp).verticalScroll(rememberScrollState())) {
            Label(stringResource(R.string.talk_length), Type.device, Modifier.padding(20.dp, 20.dp, 20.dp, 2.dp))
            Label(stringResource(R.string.talk_hint), Type.detail, Modifier.padding(20.dp, 0.dp, 20.dp, 8.dp), color = colors.text2)
            for (minutes in LENGTHS) {
                val name = if (minutes == 0) stringResource(R.string.talk_none) else stringResource(R.string.minutes, minutes)
                Line(null, name, null, onClick = {
                    choosing = false
                    hub.change(state.settings.copy(talkMinutes = minutes))
                }) { if (minutes == state.settings.talkMinutes) Icon(R.drawable.ic_check, 20.dp, colors.accentText) }
            }
            if (since != 0L) Line(null, stringResource(R.string.talk_reset), null, onClick = { choosing = false; since = System.currentTimeMillis() })
        }
    }
}

@Composable
private fun Big(@DrawableRes icon: Int, label: String, modifier: Modifier, onClick: () -> Unit) = Column(
    modifier.fillMaxHeight().clip(RoundedCornerShape(Radius.panel)).background(colors.raised).clickable(role = Role.Button, onClick = onClick),
    Arrangement.spacedBy(8.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Icon(icon, 44.dp)
    Label(label, Type.button, color = colors.text2, align = TextAlign.Center, lines = 1)
}
