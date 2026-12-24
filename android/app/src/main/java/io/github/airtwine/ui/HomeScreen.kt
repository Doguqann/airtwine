package io.github.airtwine.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.GetMultipleContents
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.airtwine.Copied
import io.github.airtwine.Hub
import io.github.airtwine.Notices
import io.github.airtwine.R
import io.github.airtwine.State
import io.github.airtwine.openAll
import io.github.airtwine.readClipboard
import kotlinx.coroutines.launch

private const val RECENT = 4

@Composable
fun HomeScreen(hub: Hub, state: State, onRemote: (Remotes) -> Unit, onAll: () -> Unit) {
    val computer = state.computer ?: return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var choosing by remember { mutableStateOf(false) }
    var finding by remember { mutableStateOf(false) }
    if (finding) FindSheet(hub, state) { finding = false }

    fun send(uris: List<Uri>, clipboard: Boolean = false) {
        if (uris.isEmpty()) return
        scope.launch {
            val files = context.openAll(uris)
            if (files.size < uris.size) hub.say(R.string.cannot_read)
            hub.sendFiles(computer.id, files, clipboard)
        }
    }

    val files = rememberLauncherForActivityResult(GetMultipleContents()) { send(it) }
    val photos = rememberLauncherForActivityResult(PickMultipleVisualMedia()) { send(it) }

    Column(
        Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(top = 10.dp, bottom = 10.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Panel {
            val several = state.computers.size > 1
            Row(
                (if (several) Modifier.clickable(role = Role.Button) { choosing = true } else Modifier)
                    .fillMaxWidth().padding(18.dp, 18.dp, 18.dp, 16.dp),
                Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
            ) {
                Icon(R.drawable.ic_laptop, 40.dp, if (computer.online) colors.text else colors.text3)
                Column(Modifier.weight(1f)) {
                    Label(computer.name, Type.device, lines = 1)
                    Label(status(computer), Type.body, color = colors.text2, lines = 2)
                }
                if (several) Icon(R.drawable.ic_caret_down, 18.dp, colors.text2)
            }
            Column(Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp), Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
                    Quick(R.drawable.ic_file_arrow_up, stringResource(R.string.file)) { files.launch("*/*") }
                    Quick(R.drawable.ic_image, stringResource(R.string.photo)) {
                        photos.launch(PickVisualMediaRequest(PickVisualMediaImagesAndVideos))
                    }
                    Quick(R.drawable.ic_clipboard_text, stringResource(R.string.clipboard)) {
                        when (val copied = context.readClipboard()) {
                            Copied.Nothing -> hub.say(R.string.clipboard_empty)
                            Copied.Private -> hub.say(R.string.clipboard_private)
                            is Copied.Text -> scope.launch { hub.say(hub.sendText(computer.id, copied.text)) }
                            is Copied.File -> send(listOf(copied.uri), clipboard = true)
                        }
                    }
                }
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
                    Quick(R.drawable.ic_mouse_simple, stringResource(R.string.touchpad)) { onRemote(Remotes.TOUCHPAD) }
                    Quick(R.drawable.ic_presentation_chart, stringResource(R.string.slides)) { onRemote(Remotes.SLIDES) }
                    Quick(R.drawable.ic_squares_four, stringResource(R.string.buttons)) { onRemote(Remotes.BUTTONS) }
                }
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
                    Quick(R.drawable.ic_folder_open, stringResource(R.string.folders)) { onRemote(Remotes.FOLDERS) }
                    Quick(R.drawable.ic_pulse, stringResource(R.string.health)) { onRemote(Remotes.HEALTH) }
                    Quick(R.drawable.ic_magnifying_glass, stringResource(R.string.find)) { finding = true }
                }
                Compose { text, sent ->
                    scope.launch {
                        val outcome = hub.sendText(computer.id, text)
                        if (outcome == R.string.sent || outcome == R.string.queued) sent()
                        hub.say(outcome)
                    }
                }
            }
        }

        state.shown.find { it.computer == computer.id }?.let { MusicPanel(hub, it) }
        Setup()
        TogetherPanel(hub, state, { onRemote(Remotes.PAPER) }) { onRemote(Remotes.SHELF) }

        Panel {
            Row(
                Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onAll).padding(18.dp, 14.dp, 18.dp, 8.dp),
                Arrangement.SpaceBetween, Alignment.CenterVertically,
            ) {
                Label(stringResource(R.string.recent), Type.heading)
                Label(stringResource(R.string.all), Type.detail, color = colors.text2)
            }
            // What is on its way is worth seeing in either direction.
            val items = state.items.filter { it.computer == computer.id && (it.incoming || it.progress.active) }.take(RECENT)
            for (item in items) ItemLine(hub, item, computer.online)
            if (items.isEmpty()) {
                Label(stringResource(R.string.recent_empty), Type.detail, Modifier.padding(18.dp, 2.dp, 18.dp, 14.dp), color = colors.text2)
            } else {
                Box(Modifier.size(6.dp))
            }
        }
    }

    if (choosing) {
        ComputerPicker(
            state.computers,
            onPick = { choosing = false; hub.change(state.settings.copy(computer = it.id)) },
            onClose = { choosing = false },
        )
    }
}

private val PickVisualMediaImagesAndVideos =
    androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageAndVideo

@Composable
fun Compose(hint: Int = R.string.write, onSend: (String, sent: () -> Unit) -> Unit) {
    val field = rememberTextFieldState()
    val ready = field.text.isNotBlank()
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.box)).background(colors.field).padding(6.dp),
        Arrangement.spacedBy(4.dp), Alignment.Bottom,
    ) {
        Box(Modifier.weight(1f).heightIn(min = 44.dp).padding(horizontal = 10.dp), Alignment.CenterStart) {
            BasicTextField(
                field, Modifier.fillMaxWidth().padding(vertical = 10.dp),
                textStyle = Type.body.copy(color = colors.text),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                lineLimits = TextFieldLineLimits.MultiLine(1, 5),
                cursorBrush = SolidColor(colors.accentText),
                decorator = { inner ->
                    if (field.text.isEmpty()) Label(stringResource(hint), Type.body, color = colors.text3, lines = 1)
                    inner()
                },
            )
        }
        Box(
            Modifier.size(44.dp).clip(RoundedCornerShape(Radius.button))
                .background(if (ready) colors.accent else colors.raisedHigh)
                .clickable(ready, role = Role.Button) { onSend(field.text.toString()) { field.clearText() } },
            Alignment.Center,
        ) { Icon(R.drawable.ic_arrow_up, 20.dp, if (ready) colors.onAccent else colors.text3, stringResource(R.string.send)) }
    }
}

/** What is still missing for the link to work well. Gone as soon as it is allowed. */
@Composable
private fun Setup() {
    val context = LocalContext.current
    var looked by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        looked++
        onPauseOrDispose {}
    }
    val permission = remember(looked) { missingPermission(context) }
    val restricted = remember(looked) { !isUnrestricted(context) }
    var asked by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { given ->
        looked++
        // After two refusals Android does not ask any more, and only its settings are left.
        if (!given && asked) openNotificationSettings(context)
        asked = true
    }
    if (permission == null && !restricted) return
    Panel(Modifier) {
        Box(Modifier.size(4.dp))
        if (permission != null) {
            val storage = permission == Manifest.permission.WRITE_EXTERNAL_STORAGE
            Line(
                if (storage) R.drawable.ic_folder_open else R.drawable.ic_bell_ringing,
                stringResource(if (storage) R.string.setup_storage else R.string.setup_notifications),
                stringResource(if (storage) R.string.setup_storage_hint else R.string.setup_notifications_hint),
                onClick = { ask.launch(permission) }, detailLines = 2,
            ) { Icon(R.drawable.ic_caret_right, 16.dp, colors.text2) }
        }
        if (restricted) {
            Line(
                R.drawable.ic_lightning, stringResource(R.string.setup_battery), stringResource(R.string.setup_battery_hint),
                onClick = { askToStayAlive(context) }, detailLines = 2,
            ) { Icon(R.drawable.ic_caret_right, 16.dp, colors.text2) }
        }
        Box(Modifier.size(4.dp))
    }
}

private fun missingPermission(context: Context): String? {
    val wanted = when {
        Build.VERSION.SDK_INT >= 33 -> Manifest.permission.POST_NOTIFICATIONS
        Build.VERSION.SDK_INT == 29 -> Manifest.permission.WRITE_EXTERNAL_STORAGE
        else -> return null
    }
    return wanted.takeIf { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
}

private fun openNotificationSettings(context: Context) = Notices.open(
    context,
    if (Build.VERSION.SDK_INT >= 33) {
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
    } else {
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
    },
)

private fun isUnrestricted(context: Context) =
    context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)

/** Staying connected to another device is what this permission is for. */
@SuppressLint("BatteryLife")
private fun askToStayAlive(context: Context) = Notices.open(
    context,
    Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", context.packageName, null)),
)
