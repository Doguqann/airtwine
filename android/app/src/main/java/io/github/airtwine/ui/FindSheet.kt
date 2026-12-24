package io.github.airtwine.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.State

/** A computer that is on can be heard and locked. One that is off can only say when it was there. */
@Composable
fun FindSheet(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val rings = state.seeking == computer.id
    var locking by remember { mutableStateOf(false) }
    if (locking) {
        Ask(
            stringResource(R.string.lock_title), stringResource(R.string.lock_hint), stringResource(R.string.lock), { hub.lock(computer.id) }, onClose,
        )
        return
    }
    Sheet(onClose) {
        Column(Modifier.padding(bottom = 10.dp)) {
            Label(computer.name, Type.device, Modifier.padding(20.dp, 20.dp, 20.dp, 6.dp), lines = 1)
            if (computer.online) {
                Line(
                    R.drawable.ic_bell_ringing, stringResource(if (rings) R.string.seek_stop else R.string.seek),
                    stringResource(if (rings) R.string.seek_on else R.string.seek_hint), onClick = { hub.seek(computer.id, !rings) }, detailLines = 2,
                )
                Line(R.drawable.ic_lock_simple, stringResource(R.string.lock), stringResource(R.string.lock_hint), onClick = { locking = true }, detailLines = 2)
            } else {
                Column(Modifier.padding(20.dp, 4.dp, 20.dp, 14.dp)) {
                    LastSeen(hub, computer.id)
                    Label(stringResource(R.string.away_hint), Type.body, color = colors.text2)
                }
            }
        }
    }
}

@Composable
fun LastSeen(hub: Hub, computer: String) {
    val time = hub.lastSeen(computer)
    if (time == 0L) return
    val flags = DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_WEEKDAY
    Label(stringResource(R.string.last_seen, DateUtils.formatDateTime(LocalContext.current, time, flags)), Type.body)
}
