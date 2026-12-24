package io.github.airtwine.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.State
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlin.time.Duration.Companion.seconds

enum class Tab(val label: Int, @DrawableRes val icon: Int, @DrawableRes val iconOn: Int) {
    DEVICE(R.string.tab_device, R.drawable.ic_devices, R.drawable.ic_devices_fill),
    ITEMS(R.string.tab_items, R.drawable.ic_arrows_down_up, R.drawable.ic_arrows_down_up_fill),
    SETTINGS(R.string.tab_settings, R.drawable.ic_gear_six, R.drawable.ic_gear_six_fill),
}

enum class Remotes { TOUCHPAD, SLIDES, BUTTONS, FOLDERS, HEALTH, SHELF, PAPER }

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MainScreen(hub: Hub, state: State) {
    var tab by rememberSaveable { mutableStateOf(Tab.DEVICE) }
    var scanning by rememberSaveable { mutableStateOf(false) }
    var remote by rememberSaveable { mutableStateOf<Remotes?>(null) }
    val pairing = state.pairing

    BackHandler(tab != Tab.DEVICE) { tab = Tab.DEVICE }
    BackHandler(remote != null) { remote = null }
    BackHandler(scanning) { scanning = false }
    BackHandler(pairing != null) { hub.stopPairing() }

    Box(Modifier.fillMaxSize().background(colors.window)) {
        when {
            pairing != null -> CompareScreen(pairing) { hub.stopPairing() }
            scanning -> ScanScreen(
                onCode = { scanning = false; hub.pair(it) },
                onClose = { scanning = false },
            )
            // Nothing flashes up before the devices are known.
            !state.ready && state.computers.isEmpty() && hub.hasDevices -> {}
            state.computers.isEmpty() -> AddScreen { scanning = true }
            remote == Remotes.TOUCHPAD -> TouchpadScreen(hub, state) { remote = null }
            remote == Remotes.SLIDES -> SlidesScreen(hub, state) { remote = null }
            remote == Remotes.FOLDERS -> FoldersScreen(hub, state) { remote = null }
            remote == Remotes.HEALTH -> HealthScreen(hub, state) { remote = null }
            remote == Remotes.SHELF -> ShelfScreen(hub, state) { remote = null }
            remote == Remotes.PAPER -> PaperScreen(hub, state) { remote = null }
            remote == Remotes.BUTTONS -> ButtonsScreen(hub, state) { remote = null }
            else -> Column {
                Box(Modifier.weight(1f).statusBarsPadding()) {
                    when (tab) {
                        Tab.DEVICE -> HomeScreen(hub, state, { remote = it }) { tab = Tab.ITEMS }
                        Tab.ITEMS -> ItemsScreen(hub, state)
                        Tab.SETTINGS -> SettingsScreen(hub, state) { scanning = true }
                    }
                }
                // While writing, the room is needed for what is above.
                if (!WindowInsets.isImeVisible) Tabs(tab) { tab = it }
            }
        }
        Messages(hub)
    }
}

@Composable
private fun Tabs(chosen: Tab, onPick: (Tab) -> Unit) = Column(Modifier.background(colors.window)) {
    Box(Modifier.fillMaxWidth().height(1.dp).background(colors.line))
    Row(Modifier.navigationBarsPadding().fillMaxWidth().selectableGroup().padding(horizontal = 10.dp)) {
        for (tab in Tab.entries) {
            val on = tab == chosen
            val ink = if (on) colors.accentText else colors.text3
            Column(
                Modifier.weight(1f).clip(RoundedCornerShape(Radius.button))
                    .selectable(on, role = Role.Tab) { onPick(tab) }.padding(vertical = 9.dp),
                Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
            ) {
                Icon(if (on) tab.iconOn else tab.icon, 24.dp, ink)
                Label(stringResource(tab.label), if (on) Type.tab.copy(fontWeight = FontWeight.SemiBold) else Type.tab, color = ink, lines = 1)
            }
        }
    }
}

/** One short sentence at the bottom, gone after a moment. */
@Composable
private fun Messages(hub: Hub) {
    var message by remember { mutableStateOf<Int?>(null) }
    var last by remember { mutableStateOf(R.string.sent) }
    LaunchedEffect(hub) {
        hub.messages.collectLatest {
            message = it
            last = it
            delay(2.6.seconds)
            message = null
        }
    }
    Box(Modifier.fillMaxSize().safeDrawingPadding().padding(20.dp, 84.dp), Alignment.BottomCenter) {
        AnimatedVisibility(message != null, enter = fadeIn(), exit = fadeOut()) {
            Label(
                stringResource(last), Type.button,
                Modifier.widthIn(max = 420.dp).clip(RoundedCornerShape(Radius.button)).background(colors.text)
                    .semantics { liveRegion = LiveRegionMode.Polite }.padding(16.dp, 11.dp),
                color = colors.window,
            )
        }
    }
}
