package io.github.airtwine.ui

import android.content.Intent
import androidx.activity.compose.LocalActivity
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.maxLength
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.airtwine.BuildConfig
import io.github.airtwine.FolderLock
import io.github.airtwine.Hub
import io.github.airtwine.Language
import io.github.airtwine.Look
import io.github.airtwine.Notices
import io.github.airtwine.R
import io.github.airtwine.State
import kotlinx.coroutines.launch
import uniffi.airtwine_ffi.Computer
import java.text.NumberFormat

@Composable
fun SettingsScreen(hub: Hub, state: State, onAdd: () -> Unit) {
    val settings = state.settings
    var forgetting by remember { mutableStateOf<Computer?>(null) }
    Column(
        Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(bottom = 16.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Label(stringResource(R.string.tab_settings), Type.title, Modifier.padding(22.dp, 14.dp, 22.dp, 2.dp))

        Heading(R.string.computers)
        Panel {
            Box(Modifier.size(4.dp))
            for (computer in state.computers) {
                Line(R.drawable.ic_laptop, computer.name, status(computer)) {
                    IconButton(R.drawable.ic_trash, stringResource(R.string.forget)) { forgetting = computer }
                }
            }
            Line(R.drawable.ic_plus, stringResource(R.string.add_computer), null, onClick = onAdd)
            Box(Modifier.size(4.dp))
        }

        Heading(R.string.shared)
        SharedPanel(hub, state)

        Heading(R.string.about_computer)
        Panel {
            Box(Modifier.size(4.dp))
            Choice(R.drawable.ic_music_notes, R.string.computer_music, stringResource(R.string.computer_music_hint), settings.computerMusic) {
                hub.change(settings.copy(computerMusic = it))
            }
            Choice(R.drawable.ic_battery_high, R.string.battery_alerts, stringResource(R.string.battery_alerts_hint, percent(20)), settings.batteryAlerts) {
                hub.change(settings.copy(batteryAlerts = it))
            }
            if (settings.batteryAlerts) {
                Choice(R.drawable.ic_lightning, R.string.battery_high, stringResource(R.string.battery_high_hint, percent(80)), settings.batteryHigh) {
                    hub.change(settings.copy(batteryHigh = it))
                }
            }
            Box(Modifier.size(4.dp))
        }

        Heading(R.string.hear)
        Pick(
            listOf(false to stringResource(R.string.sound_full), true to stringResource(R.string.sound_small)),
            settings.smallSound, Modifier.padding(horizontal = 10.dp),
        ) { hub.change(settings.copy(smallSound = it)) }
        Label(stringResource(if (settings.smallSound) R.string.sound_small_hint else R.string.sound_full_hint), Type.detail, Modifier.padding(horizontal = 22.dp), color = colors.text2)

        Heading(R.string.folders)
        Panel {
            val context = LocalContext.current
            val scope = rememberCoroutineScope()
            val title = stringResource(R.string.folders_lock_off)
            Choice(R.drawable.ic_lock_simple, R.string.folders_lock, stringResource(if (FolderLock.exists(context)) R.string.folders_lock_hint else R.string.folders_lock_none), settings.lockFolders) { on ->
                // Otherwise the lock would keep nobody out.
                scope.launch {
                    if (on || !FolderLock.exists(context) || FolderLock.open(context, title)) hub.change(hub.state.value.settings.copy(lockFolders = on))
                }
            }
        }

        Heading(R.string.phone_name)
        Panel { Name(settings.name) { hub.change(settings.copy(name = it)) } }

        Heading(R.string.look)
        Pick(
            listOf(
                Look.DARK to stringResource(R.string.look_dark),
                Look.LIGHT to stringResource(R.string.look_light),
                Look.SYSTEM to stringResource(R.string.look_system),
            ),
            settings.look, Modifier.padding(horizontal = 10.dp),
        ) { hub.change(settings.copy(look = it)) }

        Heading(R.string.language)
        LocalActivity.current?.let { activity ->
            Pick(
                listOf(
                    Language.PHONE to stringResource(R.string.look_system),
                    // Everybody finds their own, whatever is chosen.
                    Language.TURKISH to "Türkçe",
                    Language.ENGLISH to "English",
                ),
                Language.of(activity), Modifier.padding(horizontal = 10.dp),
            ) { it.use(activity) }
        }

        Panel(Modifier.padding(top = 6.dp)) { OpenLinks() }

        Label(
            stringResource(R.string.about, BuildConfig.VERSION_NAME), Type.detail,
            Modifier.padding(22.dp, 8.dp), color = colors.text2,
        )
    }
    forgetting?.let { computer ->
        Ask(
            stringResource(R.string.forget_title, computer.name), stringResource(R.string.forget_hint),
            stringResource(R.string.forget_yes), onYes = { hub.forget(computer.id) }, onClose = { forgetting = null },
        )
    }
}

private fun percent(value: Int) = NumberFormat.getPercentInstance().format(value / 100.0)

@Composable
private fun Choice(icon: Int, title: Int, detail: String, on: Boolean, onChange: (Boolean) -> Unit) = Line(
    icon, stringResource(title), detail, Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange), detailLines = 2,
) { Switch(on) }

@Composable
private fun Heading(text: Int) =
    Label(stringResource(text), Type.heading, Modifier.padding(22.dp, 6.dp, 22.dp, 0.dp), color = colors.text2)

@Composable
private fun Name(name: String, onChange: (String) -> Unit) {
    val field = rememberTextFieldState(name)
    val focus = LocalFocusManager.current
    val written = field.text.toString().trim()
    val label = stringResource(R.string.phone_name)

    fun save() {
        if (written.isNotEmpty() && written != name) onChange(written)
        focus.clearFocus()
    }

    Column(Modifier.padding(14.dp), Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Box(
                Modifier.weight(1f).heightIn(min = 46.dp).clip(RoundedCornerShape(Radius.button)).background(colors.field)
                    .padding(horizontal = 13.dp),
                Alignment.CenterStart,
            ) {
                BasicTextField(
                    field, Modifier.fillMaxWidth().padding(vertical = 11.dp).semantics { contentDescription = label },
                    textStyle = Type.body.copy(color = colors.text),
                    inputTransformation = InputTransformation.maxLength(64),
                    keyboardOptions = KeyboardOptions(KeyboardCapitalization.Words, imeAction = ImeAction.Done),
                    onKeyboardAction = { save() },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    cursorBrush = SolidColor(colors.accentText),
                )
            }
            if (written.isNotEmpty() && written != name) Button(stringResource(R.string.save), accent = true, onClick = ::save)
        }
        Label(stringResource(R.string.phone_name_hint), Type.detail, Modifier.padding(horizontal = 2.dp), color = colors.text2)
    }
}

/** Android opens pages from the background only for apps that may draw over others. */
@Composable
private fun OpenLinks() {
    val context = LocalContext.current
    var on by remember { mutableStateOf(Settings.canDrawOverlays(context)) }
    LifecycleResumeEffect(Unit) {
        on = Settings.canDrawOverlays(context)
        onPauseOrDispose {}
    }
    Line(
        R.drawable.ic_link_simple, stringResource(R.string.links_open), stringResource(R.string.links_open_hint),
        Modifier.semantics { toggleableState = if (on) ToggleableState.On else ToggleableState.Off },
        onClick = {
            val page = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.fromParts("package", context.packageName, null))
            if (!Notices.open(context, page)) hub(context).say(R.string.failed)
        },
        detailLines = 2,
    ) { Switch(on) }
}

private fun hub(context: android.content.Context) = (context.applicationContext as io.github.airtwine.App).hub
