package io.github.airtwine.ui

import android.Manifest
import android.content.Context
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.airtwine.Calls
import io.github.airtwine.Storage
import io.github.airtwine.Gallery
import io.github.airtwine.Hub
import io.github.airtwine.Messages
import io.github.airtwine.NoticeListener
import io.github.airtwine.R
import io.github.airtwine.State
import kotlinx.coroutines.launch

/** What the computer may see of this phone. */
@Composable
fun SharedPanel(hub: Hub, state: State) {
    val context = LocalContext.current
    var allowed by remember { mutableStateOf(NoticeListener.allowed(context)) }
    LifecycleResumeEffect(Unit) {
        allowed = NoticeListener.allowed(context)
        onPauseOrDispose {}
    }
    val settings = state.settings
    val notices = allowed && settings.notices
    val music = allowed && settings.music
    Panel {
        Box(Modifier.size(4.dp))
        Line(
            R.drawable.ic_bell, stringResource(R.string.notices), stringResource(if (notices) R.string.notices_on else R.string.notices_off),
            Modifier.toggleable(notices, role = Role.Switch) { on ->
                hub.shareNotices(on)
                if (on && !allowed) NoticeListener.askForAccess(context)
            },
        ) { Switch(notices) }
        Line(
            R.drawable.ic_music_notes, stringResource(R.string.music), stringResource(if (music) R.string.music_on else R.string.music_off),
            Modifier.toggleable(music, role = Role.Switch) { on ->
                hub.change(settings.copy(music = on))
                if (on && !allowed) NoticeListener.askForAccess(context)
            },
        ) { Switch(music) }
        CallsLine(hub, settings.calls)
        Permitted(
            hub, settings.texts, R.drawable.ic_chat_circle_text, R.string.texts, R.string.texts_on, R.string.texts_off, Messages.PERMISSIONS, Messages::allowed,
        ) { hub.change(hub.state.value.settings.copy(texts = it)) }
        Permitted(
            hub, settings.photos, R.drawable.ic_image, R.string.photos, R.string.photos_on, R.string.photos_off, Gallery.PERMISSIONS, Gallery::allowed,
        ) { hub.change(hub.state.value.settings.copy(photos = it)) }
        FilesLine(hub, settings.files, settings.changeFiles)
        Box(Modifier.size(4.dp))
    }
}

/** Works without the permission too, but then the computer cannot take or refuse calls of the phone itself. */
@Composable
private fun CallsLine(hub: Hub, on: Boolean) {
    val context = LocalContext.current
    var asked by rememberSaveable { mutableStateOf(false) }
    var allowed by remember { mutableStateOf(Calls.mayAnswer(context)) }
    LifecycleResumeEffect(Unit) {
        allowed = Calls.mayAnswer(context)
        onPauseOrDispose {}
    }
    val ask = rememberLauncherForActivityResult(RequestPermission()) {
        allowed = it
        asked = true
    }
    fun change(wanted: Boolean) = hub.change(hub.state.value.settings.copy(calls = wanted))
    val missing = on && !allowed && !asked
    val detail = if (missing) R.string.calls_ask else if (on) R.string.calls_on else R.string.calls_off
    Line(
        R.drawable.ic_phone_call, stringResource(R.string.calls), stringResource(detail),
        Modifier.toggleable(on, role = Role.Switch) { wanted ->
            if (wanted) change(true)
            if (wanted && !allowed || missing) ask.launch(Manifest.permission.ANSWER_PHONE_CALLS) else change(wanted)
        }, detailLines = 2,
        // A switch that is on would look as if nothing were missing.
    ) { if (missing) Icon(R.drawable.ic_caret_right, 18.dp, colors.accentText) else Switch(on) }
}

/** Android asks for this permission on a page of its own, so the switch waits until the person is back from there. */
@Composable
private fun FilesLine(hub: Hub, on: Boolean, change: Boolean) {
    val context = LocalContext.current
    var waiting by rememberSaveable { mutableStateOf(false) }
    var allowed by remember { mutableStateOf(Storage.allowed(context)) }
    fun change(wanted: Boolean) = hub.change(hub.state.value.settings.copy(files = wanted))
    LifecycleResumeEffect(Unit) {
        val before = allowed
        allowed = Storage.allowed(context)
        if (waiting && allowed) change(true) else if (allowed != before || on) hub.shareFiles()
        waiting = false
        onPauseOrDispose {}
    }
    val ask = rememberLauncherForActivityResult(RequestPermission()) {
        allowed = it
        if (it) change(true) else hub.say(R.string.denied)
    }
    val shown = allowed && on
    Line(
        R.drawable.ic_folder, stringResource(R.string.files), stringResource(if (shown) R.string.files_on else R.string.files_off),
        Modifier.toggleable(shown, role = Role.Switch) { wanted ->
            when {
                !wanted || allowed -> change(wanted)
                Build.VERSION.SDK_INT >= 30 -> {
                    waiting = true
                    Storage.askForAccess(context)
                }
                else -> ask.launch(Manifest.permission.READ_EXTERNAL_STORAGE)
            }
        }, detailLines = 2,
    ) { Switch(shown) }
    if (shown && Storage.canChange) Line(
        R.drawable.ic_trash, stringResource(R.string.change_files), stringResource(if (change) R.string.change_files_on else R.string.change_files_off),
        Modifier.toggleable(change, role = Role.Switch) { hub.change(hub.state.value.settings.copy(changeFiles = it)) }, detailLines = 2,
    ) { Switch(change) }
}

/** Something that needs a permission of its own, which is asked for when the person turns it on. */
@Composable
private fun Permitted(
    hub: Hub, on: Boolean, @DrawableRes icon: Int, @StringRes title: Int, @StringRes yes: Int, @StringRes no: Int,
    permissions: Array<String>, isAllowed: (Context) -> Boolean, change: (Boolean) -> Unit,
) {
    val context = LocalContext.current
    var allowed by remember { mutableStateOf(isAllowed(context)) }
    LifecycleResumeEffect(Unit) {
        allowed = isAllowed(context)
        onPauseOrDispose {}
    }
    val ask = rememberLauncherForActivityResult(RequestMultiplePermissions()) {
        allowed = isAllowed(context)
        if (allowed) change(true) else hub.say(R.string.denied)
    }
    val shown = allowed && on
    Line(
        icon, stringResource(title), stringResource(if (shown) yes else no),
        Modifier.toggleable(shown, role = Role.Switch) { wanted ->
            if (wanted && !allowed) ask.launch(permissions) else change(wanted)
        }, detailLines = 2,
    ) { Switch(shown) }
}
