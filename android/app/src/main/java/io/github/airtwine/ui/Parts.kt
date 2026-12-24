package io.github.airtwine.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import uniffi.airtwine_ffi.Computer
import androidx.compose.ui.res.stringResource
import io.github.airtwine.R

@Composable
fun Label(
    text: String,
    style: TextStyle,
    modifier: Modifier = Modifier,
    color: Color = colors.text,
    lines: Int = Int.MAX_VALUE,
    align: TextAlign = TextAlign.Unspecified,
) = BasicText(
    text, modifier, style.copy(color = color, textAlign = align),
    maxLines = lines, overflow = TextOverflow.Ellipsis,
)

@Composable
fun Icon(@DrawableRes id: Int, size: Dp = 22.dp, color: Color = colors.text, description: String? = null) =
    Image(painterResource(id), description, Modifier.size(size), colorFilter = ColorFilter.tint(color))

@Composable
fun Panel(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier.padding(horizontal = 10.dp).fillMaxWidth()
        .clip(RoundedCornerShape(Radius.panel)).background(colors.panel),
    content = content,
)

@Composable
fun Tile(@DrawableRes icon: Int) = Box(
    Modifier.size(38.dp).clip(RoundedCornerShape(Radius.button)).background(colors.raised),
    Alignment.Center,
) { Icon(icon, 20.dp) }

/** Icon, two lines of text and something at the end. */
@Composable
fun Line(
    @DrawableRes icon: Int?,
    title: String,
    detail: String?,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    detailLines: Int = 1,
    end: @Composable RowScope.() -> Unit = {},
) = Row(
    (if (onClick != null) modifier.clickable(role = Role.Button, onClick = onClick) else modifier)
        .fillMaxWidth().heightIn(min = 60.dp).padding(16.dp, 10.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    if (icon != null) Tile(icon)
    Column(Modifier.weight(1f)) {
        Label(title, Type.row, lines = 1)
        if (detail != null) Label(detail, Type.detail, color = colors.text2, lines = detailLines)
    }
    end()
}

@Composable
fun RowScope.Quick(@DrawableRes icon: Int, label: String, enabled: Boolean = true, onClick: () -> Unit) = Column(
    Modifier.weight(1f).alpha(if (enabled) 1f else .4f).clip(RoundedCornerShape(Radius.button)).background(colors.raised)
        .clickable(enabled, role = Role.Button, onClick = onClick).padding(top = 14.dp, bottom = 11.dp),
    Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
) {
    Icon(icon, 24.dp)
    Label(label, Type.quick, lines = 1)
}

@Composable
fun Button(
    text: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    accent: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val ink = if (accent) colors.onAccent else colors.text
    Row(
        modifier.alpha(if (enabled) 1f else .4f).clip(RoundedCornerShape(Radius.button))
            .background(if (accent) colors.accent else colors.raisedHigh)
            .clickable(enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 46.dp).padding(18.dp, 11.dp),
        Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, 20.dp, ink)
        Label(text, Type.button, color = ink, align = TextAlign.Center)
    }
}

/** Large enough to hit, although the icon is small. */
@Composable
fun IconButton(@DrawableRes icon: Int, description: String, modifier: Modifier = Modifier, filled: Boolean = false, onClick: () -> Unit) = Box(
    modifier.size(44.dp).clip(RoundedCornerShape(Radius.button)).background(if (filled) colors.raised else Color.Transparent)
        .clickable(role = Role.Button, onClick = onClick),
    Alignment.Center,
) { Icon(icon, 20.dp, if (filled) colors.text else colors.text2, description) }

/** Only shows the state. The row around it takes the taps. */
@Composable
fun Switch(on: Boolean) {
    val shift by animateDpAsState(if (on) 22.dp else 4.dp, label = "switch")
    Box(Modifier.size(46.dp, 28.dp).clip(RoundedCornerShape(10.dp)).background(if (on) colors.accent else colors.raisedHigh)) {
        Box(
            Modifier.offset { androidx.compose.ui.unit.IntOffset(shift.roundToPx(), 4.dp.roundToPx()) }.size(20.dp)
                .clip(RoundedCornerShape(6.dp)).background(if (on) colors.onAccent else colors.text3),
        )
    }
}

@Composable
fun <T> Pick(options: List<Pair<T, String>>, chosen: T, modifier: Modifier = Modifier, onPick: (T) -> Unit) = Row(
    modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.box)).background(colors.panel).padding(5.dp),
    Arrangement.spacedBy(4.dp),
) {
    for ((value, name) in options) {
        val on = value == chosen
        Box(
            Modifier.weight(1f).clip(RoundedCornerShape(Radius.button))
                .background(if (on) colors.raisedHigh else Color.Transparent)
                .selectable(on, role = Role.Tab) { onPick(value) }.heightIn(min = 42.dp).padding(6.dp, 10.dp),
            Alignment.Center,
        ) { Label(name, Type.button, color = if (on) colors.text else colors.text2, lines = 1) }
    }
}

@Composable
fun Bar(part: Float, description: String, modifier: Modifier = Modifier) = Box(
    modifier.fillMaxWidth().size(5.dp).clip(RoundedCornerShape(3.dp)).background(colors.raisedHigh)
        .clearAndSetSemantics { contentDescription = description },
) { Box(Modifier.fillMaxWidth(part.coerceIn(0f, 1f)).fillMaxHeight().background(colors.accent)) }

@Composable
fun Sheet(onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) = Dialog(onClose) {
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.panel)).background(colors.panel), content = content)
}

/** Asks before something that cannot be taken back. */
@Composable
fun Ask(title: String, detail: String, yes: String, onYes: () -> Unit, onClose: () -> Unit) = Sheet(onClose) {
    Column(Modifier.padding(22.dp), Arrangement.spacedBy(8.dp)) {
        Label(title, Type.device)
        Label(detail, Type.body, color = colors.text2)
        Row(Modifier.fillMaxWidth().padding(top = 14.dp), Arrangement.spacedBy(8.dp, Alignment.End)) {
            Button(stringResource(R.string.cancel), onClick = onClose)
            Button(yes, accent = true, onClick = { onClose(); onYes() })
        }
    }
}

@Composable
fun ComputerPicker(computers: List<Computer>, onPick: (Computer) -> Unit, onClose: () -> Unit) = Sheet(onClose) {
    Label(stringResource(R.string.which_computer), Type.device, Modifier.padding(20.dp, 20.dp, 20.dp, 8.dp))
    for (computer in computers) {
        Line(R.drawable.ic_laptop, computer.name, status(computer), onClick = { onPick(computer) })
    }
    Box(Modifier.padding(4.dp))
}

/** Reads the parts of a row as one sentence. */
fun Modifier.asOne() = semantics(mergeDescendants = true) {}
