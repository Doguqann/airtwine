package io.github.airtwine.ui

import android.view.WindowManager
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.airtwine.Access
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.Remote
import uniffi.airtwine_ffi.Computer

/** Connected while the screen is in front. */
@Composable
fun rememberRemote(hub: Hub, computer: Computer): Remote {
    val remote = remember(computer.id) { Remote(hub, computer.id) }
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(remote, computer.online, lifecycle) {
        if (computer.online) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { remote.run(context) }
    }
    return remote
}

@Composable
fun StayAwake() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
}

/** A whole screen with a way back at the top. */
@Composable
fun Page(title: String, onClose: () -> Unit, tools: @Composable RowScope.() -> Unit = {}, content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxSize().background(colors.window).safeDrawingPadding().padding(bottom = 10.dp),
    Arrangement.spacedBy(8.dp),
) {
    Row(Modifier.fillMaxWidth().padding(6.dp, 6.dp, 10.dp, 0.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        IconButton(R.drawable.ic_caret_left, stringResource(R.string.back), onClick = onClose)
        Label(title, Type.device, Modifier.weight(1f), lines = 1)
        tools()
    }
    content()
}

/** Why nothing happens yet, on top of what would work otherwise. */
@Composable
fun BoxScope.Obstacle(remote: Remote, computer: Computer) {
    val (title, hint) = when {
        !computer.online -> R.string.remote_away to R.string.remote_away_hint
        remote.access == Access.ASKING -> R.string.remote_asking to R.string.remote_asking_hint
        remote.access == Access.OLD -> R.string.remote_old to R.string.remote_old_hint
        else -> return
    }
    Box(Modifier.matchParentSize().clip(RoundedCornerShape(Radius.panel)).background(colors.panel), Alignment.Center) {
        Column(Modifier.padding(28.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
            Label(stringResource(title, computer.name), Type.device, align = TextAlign.Center)
            Label(stringResource(hint), Type.body, color = colors.text2, align = TextAlign.Center)
        }
    }
}
