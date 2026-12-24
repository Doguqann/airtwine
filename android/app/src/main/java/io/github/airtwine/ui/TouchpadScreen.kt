package io.github.airtwine.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.exponentialDecay
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.airtwine.Aim
import io.github.airtwine.Hub
import io.github.airtwine.Keys
import io.github.airtwine.R
import io.github.airtwine.Remote
import io.github.airtwine.State
import io.github.airtwine.difference
import io.github.airtwine.keyFor
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.airtwine_ffi.MouseButton
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** A second touch in this time belongs to the first one: a double click, or the start of a drag. */
private const val AGAIN = 180L
private const val TAP = 260L
private const val HOLD = 480L
/** How far a finger goes for one notch of a wheel, in dp. */
private const val NOTCH = 38f

@Composable
fun TouchpadScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val remote = rememberRemote(hub, computer)
    val context = LocalContext.current
    var typing by rememberSaveable { mutableStateOf(false) }
    var inAir by rememberSaveable { mutableStateOf(false) }
    var tuning by remember { mutableStateOf(false) }
    var held by remember { mutableStateOf(emptySet<Int>()) }
    val speed by rememberUpdatedState(state.settings.pointerSpeed)
    StayAwake()

    Page(computer.name, onClose, {
        if (remember { Aim.works(context) }) {
            IconButton(R.drawable.ic_crosshair, stringResource(R.string.air_mouse), filled = inAir) { inAir = !inAir }
        }
        IconButton(R.drawable.ic_gear_six, stringResource(R.string.pointer_speed)) { tuning = true }
    }) {
        Box(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 10.dp)) {
            if (inAir) AirPad(remote, { speed }) else Pad(remote, { speed })
            Obstacle(remote, computer)
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), Arrangement.spacedBy(8.dp)) {
            MouseKey(remote, MouseButton.LEFT, stringResource(R.string.left_button), Modifier.weight(1f))
            MouseKey(remote, MouseButton.RIGHT, stringResource(R.string.right_button), Modifier.weight(1f))
        }
        KeyRow(remote, held, { held = it }, typing) { typing = !typing }
        if (typing) Typing(remote, held) { held = emptySet() }
    }
    if (tuning) Sheet({ tuning = false }) {
        Column(Modifier.padding(22.dp), Arrangement.spacedBy(10.dp)) {
            Label(stringResource(R.string.pointer_speed), Type.device)
            Slider((state.settings.pointerSpeed - .4f) / 2.2f, stringResource(R.string.pointer_speed)) {
                hub.change(state.settings.copy(pointerSpeed = .4f + it * 2.2f))
            }
            Label(stringResource(R.string.gestures), Type.detail, color = colors.text2)
        }
    }
}

@Composable
private fun Pad(remote: Remote, speed: () -> Float) {
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val hand = remember(remote) { Hand(remote, scope, haptics, speed) }
    val label = stringResource(R.string.touchpad)
    Box(
        Modifier.fillMaxSize().systemGestureExclusion().clip(RoundedCornerShape(Radius.panel)).background(colors.panel)
            .semantics {
                contentDescription = label
                onClick { remote.click(MouseButton.LEFT); true }
            }
            .pointerInput(hand) { with(hand) { listen() } },
        Alignment.Center,
    ) { Icon(R.drawable.ic_mouse_simple, 34.dp, colors.line) }
}

/** Remembers between two touches what the first one was. */
private class Hand(val remote: Remote, val scope: CoroutineScope, val haptics: HapticFeedback, val speed: () -> Float) {
    /** Runs while the button of a tap is still down. */
    private var release: Job? = null
    private var rolling: Job? = null

    private fun tap() {
        remote.button(MouseButton.LEFT, true)
        release = scope.launch {
            delay(AGAIN)
            remote.button(MouseButton.LEFT, false)
            release = null
        }
    }

    private fun takeOver(): Boolean {
        val held = release ?: return false
        held.cancel()
        release = null
        return true
    }

    suspend fun PointerInputScope.listen() = awaitEachGesture {
        val first = awaitFirstDown(requireUnconsumed = false)
        rolling?.cancel()
        val holds = takeOver()
        val start = first.uptimeMillis
        val slop = viewConfiguration.touchSlop
        val velocity = VelocityTracker()
        var fingers = 1
        var moved = false
        var pinching: Boolean? = null
        var way = Offset.Zero
        var spread = 0f
        var last = start
        var done = false

        while (true) {
            val event = if (!moved && !holds && fingers == 1) {
                withTimeoutOrNull(max(1, HOLD - (last - start))) { awaitPointerEvent() }
            } else {
                awaitPointerEvent()
            }
            if (event == null) {
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                remote.click(MouseButton.RIGHT)
                done = true
                moved = true
                continue
            }
            event.changes.forEach { it.consume() }
            val now = event.changes.first().uptimeMillis
            val down = event.changes.count { it.pressed }
            if (down == 0) {
                last = now
                break
            }
            if (down > fingers) {
                fingers = down
                way = Offset.Zero
                spread = 0f
                continue
            }
            val step = event.calculatePan() / density
            val time = max(1, now - last)
            last = now
            if (done || down < fingers || step == Offset.Zero && fingers == 1) continue
            way += step
            val size = event.calculateCentroidSize(useCurrent = true) - event.calculateCentroidSize(useCurrent = false)
            spread += size / density
            if (!moved && way.getDistance() * density < slop && abs(spread) * density < slop) continue
            // What it took to be sure is not lost.
            val by = if (moved) step else way
            moved = true
            when (fingers) {
                1 -> {
                    val quick = min(by.getDistance() / time, 3f)
                    val factor = speed() * (.8f + quick * .8f)
                    remote.move(by.x * factor, by.y * factor)
                }
                2 -> {
                    if (pinching == null) {
                        pinching = abs(spread) > way.getDistance()
                        if (pinching == true) remote.key(Keys.CTRL, true)
                    }
                    if (pinching == true) {
                        remote.scroll(0f, -size / density / 12f)
                    } else {
                        remote.scroll(-by.x / NOTCH, -by.y / NOTCH)
                        velocity.addPosition(now, way)
                    }
                }
                else -> if (way.getDistance() > 50f) {
                    done = true
                    if (abs(way.y) > abs(way.x)) {
                        if (way.y < 0) remote.press(Keys.WIN, Keys.TAB) else remote.press(Keys.WIN, Keys.D)
                    } else {
                        remote.press(Keys.ALT, *(if (way.x > 0) intArrayOf(Keys.TAB) else intArrayOf(Keys.SHIFT, Keys.TAB)))
                    }
                }
            }
        }

        if (pinching == true) remote.key(Keys.CTRL, false)
        val tapped = !moved && last - start < TAP
        when {
            holds -> {
                remote.button(MouseButton.LEFT, false)
                if (tapped) tap()
            }
            tapped && fingers == 1 -> tap()
            tapped && fingers == 2 -> remote.click(MouseButton.RIGHT)
            tapped && fingers == 3 -> remote.click(MouseButton.MIDDLE)
            fingers == 2 && moved && pinching != true -> roll(velocity.calculateVelocity().y)
        }
    }

    /** Goes on for a moment, like a page on the phone. */
    private fun roll(velocity: Float) {
        if (abs(velocity) < 250f) return
        rolling = scope.launch {
            var before = 0f
            AnimationState(0f, velocity).animateDecay(exponentialDecay(frictionMultiplier = 1.3f)) {
                remote.scroll(0f, (before - value) / NOTCH)
                before = value
            }
        }
    }
}

/** The pointer follows the phone in the hand, but only while a finger is here. */
@Composable
private fun AirPad(remote: Remote, speed: () -> Float) {
    val context = LocalContext.current
    var on by remember { mutableStateOf(false) }
    val aim = remember(remote) { Aim(context) { x, y -> remote.move(x * speed(), y * speed()) } }
    DisposableEffect(aim) { onDispose { aim.stop() } }
    val label = stringResource(R.string.air_hint)
    Box(
        Modifier.fillMaxSize().clip(RoundedCornerShape(Radius.panel)).background(if (on) colors.raised else colors.panel)
            .clearAndSetSemantics {
                contentDescription = label
                onClick { remote.click(MouseButton.LEFT); true }
            }
            .pointerInput(aim) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    on = true
                    aim.start()
                    val up = waitForUpOrCancellation()
                    aim.stop()
                    on = false
                    if (up != null && up.uptimeMillis - down.uptimeMillis < TAP) remote.click(MouseButton.LEFT)
                }
            },
        Alignment.Center,
    ) {
        Column(Modifier.padding(30.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
            Icon(R.drawable.ic_crosshair, 40.dp, if (on) colors.accentText else colors.text3)
            Label(label, Type.body, color = colors.text2, align = TextAlign.Center)
        }
    }
}

@Composable
private fun MouseKey(remote: Remote, button: MouseButton, label: String, modifier: Modifier) =
    HoldKey(label, modifier.height(54.dp)) { remote.button(button, it) }

/** Down as long as the finger is. */
@Composable
fun HoldKey(
    label: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    on: Boolean = false,
    onHold: (Boolean) -> Unit,
) {
    var down by remember { mutableStateOf(false) }
    val tell by rememberUpdatedState(onHold)
    val ink = if (on) colors.onAccent else colors.text
    Box(
        modifier.clip(RoundedCornerShape(Radius.button))
            .background(if (on) colors.accent else if (down) colors.raisedHigh else colors.raised)
            .clearAndSetSemantics {
                contentDescription = label
                onClick { tell(true); tell(false); true }
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown().consume()
                    down = true
                    tell(true)
                    try {
                        do {
                            val event = awaitPointerEvent()
                            event.changes.forEach { it.consume() }
                        } while (event.changes.any { it.pressed })
                    } finally {
                        down = false
                        tell(false)
                    }
                }
            },
        Alignment.Center,
    ) { if (icon != null) Icon(icon, 22.dp, ink) else Label(label, Type.button, color = ink, lines = 1) }
}

/** What the keyboard of a phone does not have. */
@Composable
private fun KeyRow(remote: Remote, held: Set<Int>, onHeld: (Set<Int>) -> Unit, typing: Boolean, onType: () -> Unit) {
    var functions by rememberSaveable { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    fun modifier(code: Int) {
        // The Windows key also means something alone: the second tap presses it.
        if (code == Keys.WIN && code in held) remote.press(Keys.WIN)
        onHeld(if (code in held) held - code else held + code)
    }

    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        Key(stringResource(R.string.keyboard), typing, R.drawable.ic_keyboard, onType)
        Key("Fn", functions) { functions = !functions }
        if (functions) {
            for (n in 1..12) Repeating(remote, scope, held, onHeld, "F$n", Keys.F1 + n - 1)
        } else {
            Repeating(remote, scope, held, onHeld, "Esc", Keys.ESCAPE)
            for ((name, code) in listOf("Ctrl" to Keys.CTRL, "Alt" to Keys.ALT, "Shift" to Keys.SHIFT, "Win" to Keys.WIN)) {
                Key(name, code in held) { modifier(code) }
            }
            Repeating(remote, scope, held, onHeld, "Tab", Keys.TAB)
            Repeating(remote, scope, held, onHeld, stringResource(R.string.key_left), Keys.LEFT, R.drawable.ic_arrow_left)
            Repeating(remote, scope, held, onHeld, stringResource(R.string.key_up), Keys.UP, R.drawable.ic_arrow_up)
            Repeating(remote, scope, held, onHeld, stringResource(R.string.key_down), Keys.DOWN, R.drawable.ic_arrow_down)
            Repeating(remote, scope, held, onHeld, stringResource(R.string.key_right), Keys.RIGHT, R.drawable.ic_arrow_right)
            Repeating(remote, scope, held, onHeld, "Enter", Keys.ENTER)
            Repeating(remote, scope, held, onHeld, "Del", Keys.DELETE)
            Repeating(remote, scope, held, onHeld, "Home", Keys.HOME)
            Repeating(remote, scope, held, onHeld, "End", Keys.END)
            Repeating(remote, scope, held, onHeld, "PgUp", Keys.PAGE_UP)
            Repeating(remote, scope, held, onHeld, "PgDn", Keys.PAGE_DOWN)
        }
    }
}

@Composable
private fun Key(name: String, on: Boolean, @DrawableRes icon: Int? = null, onClick: () -> Unit) {
    val ink = if (on) colors.onAccent else colors.text
    Box(
        Modifier.height(44.dp).widthIn(min = 48.dp).clip(RoundedCornerShape(Radius.button))
            .background(if (on) colors.accent else colors.raised)
            .toggleable(on, role = Role.Switch) { onClick() }.padding(horizontal = 13.dp),
        Alignment.Center,
    ) { if (icon != null) Icon(icon, 22.dp, ink, name) else Label(name, Type.button, color = ink, lines = 1) }
}

/** Again and again while it is held, like a real one. A short touch that becomes a scroll does nothing. */
@Composable
private fun Repeating(
    remote: Remote, scope: CoroutineScope, held: Set<Int>, onHeld: (Set<Int>) -> Unit,
    name: String, code: Int, @DrawableRes icon: Int? = null,
) {
    val modifiers by rememberUpdatedState(held)
    val done by rememberUpdatedState(onHeld)
    var down by remember { mutableStateOf(false) }
    Box(
        Modifier.height(44.dp).widthIn(min = 48.dp).clip(RoundedCornerShape(Radius.button))
            .background(if (down) colors.raisedHigh else colors.raised)
            .clearAndSetSemantics {
                contentDescription = name
                onClick { remote.press(*modifiers.toIntArray(), code); done(emptySet()); true }
            }
            .pointerInput(code) {
                awaitEachGesture {
                    awaitFirstDown()
                    down = true
                    var repeated = false
                    val again = scope.launch {
                        delay(420)
                        repeated = true
                        for (one in modifiers) remote.key(one, true)
                        while (true) {
                            remote.key(code, true)
                            delay(45)
                        }
                    }
                    val up = waitForUpOrCancellation()
                    again.cancel()
                    down = false
                    if (repeated) {
                        remote.key(code, false)
                        for (one in modifiers) remote.key(one, false)
                    } else if (up != null) {
                        remote.press(*modifiers.toIntArray(), code)
                    }
                    if (repeated || up != null) done(emptySet())
                }
            }
            .padding(horizontal = 13.dp),
        Alignment.Center,
    ) { if (icon != null) Icon(icon, 20.dp) else Label(name, Type.button, lines = 1) }
}

/** Stands before the text, so that the keyboard has something to take away when the field looks empty. */
private const val START = "\u200B"
private const val LONG = 400

/** Everything that happens to this text also happens on the computer, suggestions of the keyboard included. */
@Composable
private fun Typing(remote: Remote, held: Set<Int>, onUsed: () -> Unit) {
    var field by remember { mutableStateOf(TextFieldValue(START, TextRange(1))) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val label = stringResource(R.string.type_hint)

    fun reset() {
        field = TextFieldValue(START, TextRange(1))
    }

    fun change(new: TextFieldValue) {
        val old = field.text
        if (!new.text.startsWith(START)) {
            // The invisible one went away: something before the text has to go.
            remote.write(1 + old.codePointCount(1, old.length), new.text)
            return reset()
        }
        val (erase, text) = difference(old, new.text)
        val key = text.singleOrNull()?.let(::keyFor)
        if (held.isNotEmpty() && erase == 0 && key != null) {
            remote.press(*held.toIntArray(), key)
            onUsed()
            return reset()
        }
        if (erase > 0 || text.isNotEmpty()) remote.write(erase, text)
        // The place of the cursor on the computer is not known here, so it stays at the end.
        field = if (new.selection.collapsed && new.selection.end == new.text.length) new else new.copy(selection = TextRange(new.text.length))
        if ('\n' in text || new.text.length > LONG && text.endsWith(' ')) reset()
    }

    Box(
        Modifier.padding(horizontal = 10.dp).fillMaxWidth().heightIn(min = 46.dp).clip(RoundedCornerShape(Radius.button))
            .background(colors.field).padding(horizontal = 14.dp, vertical = 11.dp),
        Alignment.CenterStart,
    ) {
        if (field.text == START) Label(label, Type.body, color = colors.text3, lines = 1)
        BasicTextField(
            field, ::change, Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = label },
            textStyle = Type.body.copy(color = colors.text), maxLines = 2, cursorBrush = SolidColor(colors.accentText),
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.None),
        )
    }
}
