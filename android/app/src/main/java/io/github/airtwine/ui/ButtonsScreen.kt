package io.github.airtwine.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.Run
import io.github.airtwine.State
import uniffi.airtwine_ffi.Ending
import uniffi.airtwine_ffi.Tile as BoardTile

@Composable
fun ButtonsScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val board = state.boards[computer.id]
    val pages = board?.pages.orEmpty()
    var chosen by rememberSaveable(computer.id) { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf<BoardTile?>(null) }
    val haptics = LocalHapticFeedback.current
    // The computer knows which program is in front.
    LaunchedEffect(board?.front) { board?.front?.takeIf { it.isNotEmpty() }?.let { chosen = it } }
    val page = pages.find { it.id == chosen } ?: pages.firstOrNull()

    Page(stringResource(R.string.buttons), onClose) {
        if (pages.size > 1) Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp), Arrangement.spacedBy(6.dp),
        ) {
            for (one in pages) {
                val on = one == page
                Box(
                    Modifier.clip(RoundedCornerShape(Radius.button)).background(if (on) colors.raisedHigh else Color.Transparent)
                        .selectable(on, role = Role.Tab) { chosen = one.id }.heightIn(min = 42.dp).padding(15.dp, 10.dp),
                    Alignment.Center,
                ) { Label(one.name, Type.button, color = if (on) colors.text else colors.text2, lines = 1) }
            }
        }
        if (page == null || page.tiles.isEmpty()) {
            val hint = if (computer.online) R.string.no_buttons_hint else R.string.remote_away_hint
            Column(
                Modifier.weight(1f).fillMaxWidth().padding(34.dp),
                Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
            ) {
                Label(stringResource(R.string.no_buttons), Type.device, align = TextAlign.Center)
                Label(stringResource(hint), Type.body, color = colors.text2, align = TextAlign.Center)
            }
        } else {
            LazyVerticalGrid(
                GridCells.Adaptive(104.dp), Modifier.weight(1f), contentPadding = PaddingValues(10.dp, 2.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(page.tiles, key = { it.id }) { tile ->
                    Square(tile) {
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        if (tile.confirm || tile.fields.isNotEmpty()) asking = tile else hub.press(computer.id, tile)
                    }
                }
            }
        }
    }
    asking?.let { tile ->
        Question(tile, onClose = { asking = null }) { values ->
            asking = null
            hub.press(computer.id, tile, values)
        }
    }
    state.run?.let { Output(it, onStop = { hub.stopRun(it) }, onClose = hub::closeRun) }
}

@Composable
private fun Square(tile: BoardTile, onClick: () -> Unit) {
    val tint = TileColors[tile.color]?.let { (dark, light) -> if (colors == DarkColors) dark else light }
    val ink = if (tile.on) colors.onAccent else colors.text
    Column(
        Modifier.height(104.dp).clip(RoundedCornerShape(Radius.box)).background(if (tile.on) colors.accent else colors.raised)
            .clickable(role = Role.Button, onClick = onClick).padding(8.dp),
        Arrangement.spacedBy(9.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Icon(TileIcons[tile.icon] ?: R.drawable.ic_lightning, 30.dp, if (tile.on) ink else tint ?: ink)
        Label(tile.label, Type.quick, color = ink, lines = 2, align = TextAlign.Center)
    }
}

/** Asks before it is pressed, and for what the command needs to know. */
@Composable
private fun Question(tile: BoardTile, onClose: () -> Unit, onYes: (List<String>) -> Unit) = Sheet(onClose) {
    val fields = tile.fields.map { it to rememberTextFieldState(it.value) }
    Column(Modifier.imePadding().verticalScroll(rememberScrollState()).padding(22.dp), Arrangement.spacedBy(10.dp)) {
        Label(tile.label, Type.device)
        if (fields.isEmpty()) Label(stringResource(R.string.press_sure), Type.body, color = colors.text2)
        for ((field, text) in fields) {
            Label(field.name, Type.detail, color = colors.text2)
            Box(Modifier.fillMaxWidth().heightIn(min = 46.dp).clip(RoundedCornerShape(Radius.button)).background(colors.field).padding(13.dp, 11.dp)) {
                BasicTextField(
                    text, Modifier.fillMaxWidth().semantics { contentDescription = field.name },
                    textStyle = Type.body.copy(color = colors.text),
                    lineLimits = TextFieldLineLimits.SingleLine, cursorBrush = SolidColor(colors.accentText),
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 10.dp), Arrangement.spacedBy(8.dp, Alignment.End)) {
            Button(stringResource(R.string.cancel), onClick = onClose)
            Button(stringResource(R.string.run), accent = true, onClick = { onYes(fields.map { it.second.text.toString() }) })
        }
    }
}

@Composable
private fun Output(run: Run, onStop: () -> Unit, onClose: () -> Unit) = Sheet(onClose) {
    val scroll = rememberScrollState()
    LaunchedEffect(run.text) { scroll.scrollTo(scroll.maxValue) }
    Column(Modifier.padding(22.dp), Arrangement.spacedBy(10.dp)) {
        Label(run.label, Type.device, lines = 1)
        Label(
            stringResource(
                when (run.ending) {
                    null -> R.string.run_on
                    Ending.GOOD -> R.string.run_good
                    Ending.FAILED -> R.string.run_failed
                    Ending.STOPPED -> R.string.run_stopped
                    Ending.TIMED_OUT -> R.string.run_late
                },
            ),
            Type.body, color = colors.text2,
        )
        if (run.text.isNotBlank()) {
            Box(
                Modifier.fillMaxWidth().heightIn(max = 340.dp).clip(RoundedCornerShape(Radius.button)).background(colors.window)
                    .verticalScroll(scroll).padding(12.dp, 10.dp),
            ) { Label(run.text.trimEnd(), Type.detail.copy(fontFamily = FontFamily.Monospace)) }
        }
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), Arrangement.spacedBy(8.dp, Alignment.End)) {
            if (run.ending == null) Button(stringResource(R.string.stop), onClick = onStop)
            Button(stringResource(R.string.close), accent = true, onClick = onClose)
        }
    }
}
