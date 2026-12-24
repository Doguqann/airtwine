package io.github.airtwine.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.airtwine.Focus
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.State
import kotlinx.coroutines.delay
import uniffi.airtwine_ffi.Route

private val CHOICES = listOf(25, 45, 90)

/** What both devices do together for a while. */
@Composable
fun TogetherPanel(hub: Hub, state: State, onPaper: () -> Unit, onShelf: () -> Unit) {
    var choosing by remember { mutableStateOf(false) }
    val on = state.focusUntil > 0
    Panel {
        Column(Modifier.padding(vertical = 4.dp)) {
            Line(R.drawable.ic_file_pdf, stringResource(R.string.paper), stringResource(R.string.paper_about), onClick = onPaper) {
                Icon(R.drawable.ic_caret_right, 18.dp, colors.text3)
            }
            Line(
                R.drawable.ic_tray, stringResource(R.string.shelf),
                if (state.shelf.isEmpty()) stringResource(R.string.shelf_about) else pluralStringResource(R.plurals.shelf_count, state.shelf.size, state.shelf.size),
                onClick = onShelf,
            ) { Icon(R.drawable.ic_caret_right, 18.dp, colors.text3) }
            Line(
                R.drawable.ic_timer, stringResource(R.string.focus),
                if (on) stringResource(R.string.minutes_left, minutesTo(state.focusUntil)) else stringResource(R.string.focus_hint),
                onClick = { if (!on) choosing = true }, detailLines = 2,
            ) { if (on) Button(stringResource(R.string.focus_end)) { hub.focus(0) } }
            HearLine(hub, state)
        }
    }
    if (choosing) FocusSheet(hub) { choosing = false }
}

/** The sound of the computer on this phone, or in its headphones. */
@Composable
private fun HearLine(hub: Hub, state: State) {
    val computer = state.computer ?: return
    var asking by remember { mutableStateOf(false) }
    val on = state.hearing == computer.id
    Line(
        R.drawable.ic_speaker_high, stringResource(R.string.hear), stringResource(if (on) R.string.hear_on else R.string.hear_off),
        Modifier.toggleable(on, computer.online || on, Role.Switch) { wanted ->
            when {
                !wanted -> hub.hear(null)
                // Nobody's mobile data by accident.
                computer.route != Route.LOCAL -> asking = true
                else -> hub.hear(computer.id)
            }
        }, detailLines = 2,
    ) { Switch(on) }
    if (asking) Ask(stringResource(R.string.hear_far), stringResource(if (state.settings.smallSound) R.string.hear_far_small else R.string.hear_far_hint), stringResource(R.string.hear_start), { hub.hear(computer.id) }) { asking = false }
}

@Composable
private fun minutesTo(until: Long): Int {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(until) {
        while (true) {
            now = System.currentTimeMillis()
            delay(5_000)
        }
    }
    return ((until - now + 59_999) / 60_000).toInt().coerceAtLeast(0)
}

@Composable
private fun FocusSheet(hub: Hub, onClose: () -> Unit) = Sheet(onClose) {
    val context = LocalContext.current
    var allowed by remember { mutableStateOf(Focus.allowed(context)) }
    LifecycleResumeEffect(Unit) {
        allowed = Focus.allowed(context)
        onPauseOrDispose {}
    }
    Column(Modifier.padding(22.dp), Arrangement.spacedBy(8.dp)) {
        Label(stringResource(R.string.focus), Type.device)
        Label(stringResource(if (allowed) R.string.focus_what else R.string.focus_access), Type.body, color = colors.text2)
        if (!allowed) Button(stringResource(R.string.focus_allow), Modifier.padding(top = 6.dp)) { Focus.askForAccess(context) }
        Row(Modifier.fillMaxWidth().padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
            for (minutes in CHOICES) Button(stringResource(R.string.minutes_short, minutes), Modifier.weight(1f)) {
                onClose()
                hub.focus(minutes)
            }
        }
    }
}
