package io.github.airtwine.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.Item
import io.github.airtwine.Kind
import io.github.airtwine.Notices
import io.github.airtwine.Progress
import io.github.airtwine.R
import io.github.airtwine.State
import io.github.airtwine.percent

@Composable
fun ItemsScreen(hub: Hub, state: State) {
    var incoming by rememberSaveable { mutableStateOf(true) }
    val online = state.computers.filter { it.online }.map { it.id }
    val items = state.items.filter { it.incoming == incoming }
    Column(Modifier.fillMaxSize()) {
        Label(stringResource(R.string.tab_items), Type.title, Modifier.padding(22.dp, 14.dp, 22.dp, 12.dp))
        Pick(
            listOf(true to stringResource(R.string.received), false to stringResource(R.string.sent_tab)),
            incoming, Modifier.padding(horizontal = 10.dp),
        ) { incoming = it }
        if (items.isEmpty()) {
            Column(
                Modifier.fillMaxSize().padding(36.dp), Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
            ) {
                Label(stringResource(if (incoming) R.string.received_empty else R.string.sent_empty), Type.row, align = TextAlign.Center)
                Label(
                    stringResource(if (incoming) R.string.recent_empty else R.string.sent_empty_hint),
                    Type.detail, color = colors.text2, align = TextAlign.Center,
                )
            }
        } else {
            Panel(Modifier.padding(top = 10.dp, bottom = 10.dp).weight(1f, fill = false)) {
                LazyColumn(contentPadding = PaddingValues(vertical = 6.dp)) {
                    items(items, key = { it.id }) { ItemLine(hub, it, it.computer in online) }
                }
            }
        }
    }
}

@Composable
fun ItemLine(hub: Hub, item: Item, online: Boolean) {
    val context = LocalContext.current
    var menu by remember(item.id) { mutableStateOf(false) }

    fun open() {
        val opened = when (item.kind) {
            Kind.TEXT -> {
                hub.copy(item.text)
                hub.say(R.string.copied)
                true
            }
            Kind.LINK -> Notices.open(context, Intent(Intent.ACTION_VIEW, Uri.parse(item.text)))
            Kind.FILE -> {
                val uri = item.uri
                if (uri == null) menu = true
                uri == null || Notices.open(context, Notices.viewFile(context, Uri.parse(uri)))
            }
        }
        if (!opened) hub.say(R.string.no_app)
    }

    Column(
        Modifier.fillMaxWidth().combinedClickable(role = Role.Button, onLongClick = { menu = true }, onClick = ::open),
    ) {
        val wide = item.progress == Progress.NEEDS_CONSENT
        Line(item.icon(), item.title(), item.detail(online), detailLines = if (wide) 4 else 2) {
            if (item.progress.active) {
                IconButton(R.drawable.ic_x, stringResource(R.string.cancel)) { hub.cancel(item) }
            }
        }
        if (item.progress == Progress.RUNNING) {
            val part = percent(item.done, item.size)
            Bar(part / 100f, stringResource(R.string.percent_done, part), Modifier.padding(68.dp, 0.dp, 16.dp, 10.dp))
        }
        if (wide) {
            Row(Modifier.fillMaxWidth().padding(16.dp, 0.dp, 16.dp, 10.dp), Arrangement.End) {
                Button(stringResource(R.string.send_anyway)) { hub.allowRelay(item) }
            }
        }
    }
    if (menu) ItemMenu(hub, item) { menu = false }
}

@Composable
private fun ItemMenu(hub: Hub, item: Item, onClose: () -> Unit) = Sheet(onClose) {
    val context = LocalContext.current
    val chooser = stringResource(R.string.share)
    Label(item.title(), Type.heading, Modifier.padding(18.dp, 18.dp, 18.dp, 8.dp), lines = 2)

    @Composable
    fun choice(icon: Int, text: Int, action: () -> Unit) = Line(icon, stringResource(text), null, onClick = { onClose(); action() })

    if (item.kind != Kind.FILE) {
        choice(R.drawable.ic_copy, R.string.copy) {
            hub.copy(item.text)
            hub.say(R.string.copied)
        }
    }
    val uri = item.uri?.let(Uri::parse)
    if (item.kind != Kind.FILE || uri != null) {
        choice(R.drawable.ic_share_network, R.string.share) {
            val send = Intent(Intent.ACTION_SEND)
            if (uri != null) {
                send.setType(context.contentResolver.getType(uri) ?: "*/*").putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } else {
                send.setType("text/plain").putExtra(Intent.EXTRA_TEXT, item.text)
            }
            Notices.open(context, Intent.createChooser(send, chooser))
        }
    }
    if (!item.progress.active) choice(R.drawable.ic_trash, R.string.remove) { hub.remove(item) }
    Box(Modifier.padding(4.dp))
}
