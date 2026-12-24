package io.github.airtwine.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.State
import java.text.NumberFormat

/** How the computer is doing. It measures only while this is open. */
@Composable
fun HealthScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(computer.id, computer.online, lifecycle) {
        if (computer.online) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { hub.watchHealth(computer.id) }
    }
    val health = state.health?.takeIf { it.first == computer.id }?.second
    Page(computer.name, onClose) {
        if (health == null) {
            if (!computer.online) {
                Column(Modifier.fillMaxWidth().padding(34.dp, 90.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
                    Label(stringResource(R.string.remote_away, computer.name), Type.device, align = TextAlign.Center)
                    LastSeen(hub, computer.id)
                }
            }
            return@Page
        }
        Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(10.dp)) {
            Panel {
                Column(Modifier.padding(18.dp), Arrangement.spacedBy(18.dp)) {
                    Gauge(stringResource(R.string.processor), percent(health.processor.toInt()), health.processor.toInt() / 100f)
                    Gauge(
                        stringResource(R.string.memory), "${size(health.memoryUsed)} / ${size(health.memory)}",
                        part(health.memoryUsed, health.memory),
                    )
                    for (disk in health.disks) Gauge(
                        stringResource(R.string.disk, disk.name), stringResource(R.string.disk_free, size(disk.free)),
                        part(disk.size - disk.free, disk.size),
                    )
                }
            }
            Panel {
                Column(Modifier.padding(18.dp), Arrangement.spacedBy(12.dp)) {
                    Fact(stringResource(R.string.rate_in), stringResource(R.string.per_second, size(health.received)))
                    Fact(stringResource(R.string.rate_out), stringResource(R.string.per_second, size(health.sent)))
                    computer.battery?.let { Fact(stringResource(R.string.battery_name), percent(it.toInt())) }
                    Fact(stringResource(R.string.running_for), duration(health.runningFor.toLong()))
                }
            }
            Panel {
                Column(Modifier.padding(18.dp), Arrangement.spacedBy(12.dp)) {
                    Label(stringResource(R.string.busiest), Type.heading)
                    for (process in health.processes) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
                        Label(process.name, Type.body, Modifier.weight(1f), lines = 1)
                        Label(size(process.memory), Type.body, color = colors.text2)
                        Label(percent(process.processor.toInt()), Type.body, Modifier.widthIn(min = 40.dp), align = TextAlign.End)
                    }
                }
            }
        }
    }
}

@Composable
private fun Gauge(name: String, value: String, part: Float) = Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
    Fact(name, value)
    Bar(part, "$name $value")
}

@Composable
private fun Fact(name: String, value: String) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
    Label(name, Type.row)
    Label(value, Type.body, color = colors.text2)
}

/** Counted in steps of 1024 like Windows does, not of 1000 like Android. */
private fun size(bytes: ULong): String {
    var value = bytes.toDouble()
    val unit = listOf("B", "KB", "MB", "GB", "TB").first { unit -> value < 1000 || unit == "TB" || false.also { value /= 1024 } }
    val format = NumberFormat.getInstance().apply { maximumFractionDigits = if (value < 10 && unit != "B") 1 else 0 }
    return "${format.format(value)} $unit"
}

private fun percent(value: Int): String = NumberFormat.getPercentInstance().format(value / 100.0)

private fun part(some: ULong, all: ULong) = if (all == 0uL) 0f else (some.toDouble() / all.toDouble()).toFloat().coerceIn(0f, 1f)

@Composable
private fun duration(seconds: Long): String {
    val (days, hours, minutes) = Triple(seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60)
    return if (days > 0) stringResource(R.string.days_hours, days, hours) else stringResource(R.string.hours_minutes, hours, minutes)
}
