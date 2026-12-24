package io.github.airtwine.ui

import android.content.Intent
import android.net.Uri
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.GetMultipleContents
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.airtwine.Hub
import io.github.airtwine.Notices
import io.github.airtwine.R
import io.github.airtwine.State
import io.github.airtwine.isAddress
import io.github.airtwine.openAll
import io.github.airtwine.percent
import io.github.airtwine.shelfUri
import kotlinx.coroutines.launch
import uniffi.airtwine_ffi.Route
import uniffi.airtwine_ffi.ShelfEntry

private val ShelfEntry.isFile get() = name.isNotEmpty()

/** Notes, links and files that this phone and the computers have in common. */
@Composable
fun ShelfScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val files = rememberLauncherForActivityResult(GetMultipleContents()) { uris ->
        if (uris.isNotEmpty()) scope.launch {
            val opened = context.openAll(uris)
            if (opened.size < uris.size) hub.say(R.string.cannot_read)
            hub.shelveFiles(opened)
        }
    }
    Page(stringResource(R.string.shelf), onClose) {
        Column(Modifier.weight(1f)) {
            if (state.shelf.isEmpty()) {
                Column(
                    Modifier.fillMaxWidth().weight(1f).padding(34.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
                ) {
                    Label(stringResource(R.string.shelf_empty), Type.device, align = TextAlign.Center)
                    Label(stringResource(R.string.shelf_empty_hint), Type.body, color = colors.text2, align = TextAlign.Center)
                }
            } else {
                Panel(Modifier.weight(1f, fill = false)) {
                    LazyColumn(contentPadding = PaddingValues(vertical = 6.dp)) {
                        items(state.shelf, key = { it.id.toLong() }) { ShelfLine(hub, state, it) }
                        item { Label(stringResource(R.string.shelf_hint), Type.detail, Modifier.padding(18.dp, 10.dp), color = colors.text2) }
                    }
                }
            }
        }
        Panel {
            Row(Modifier.padding(8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                IconButton(R.drawable.ic_plus, stringResource(R.string.shelf_add_file)) { files.launch("*/*") }
                Box(Modifier.weight(1f)) {
                    Compose(R.string.shelf_write) { text, sent -> scope.launch { if (hub.shelveNote(text)) sent() } }
                }
            }
        }
    }
}

@Composable
private fun ShelfLine(hub: Hub, state: State, entry: ShelfEntry) {
    val context = LocalContext.current
    var menu by remember(entry.id) { mutableStateOf(false) }
    var asking by remember(entry.id) { mutableStateOf(false) }
    val done = entry.done?.toLong()
    val size = entry.size.toLong()

    fun open() {
        val path = entry.path
        val opened = when {
            !entry.isFile && isAddress(entry.text) -> Notices.open(context, Intent(Intent.ACTION_VIEW, Uri.parse(entry.text)))
            !entry.isFile -> {
                hub.copy(entry.text)
                hub.say(R.string.copied)
                true
            }
            path != null -> Notices.open(context, Notices.viewFile(context, shelfUri(context, path)))
            done != null -> true
            else -> {
                val near = state.computers.any { it.online && it.route == Route.LOCAL }
                if (!near && entry.size > LARGE) asking = true else hub.fetchShelved(entry)
                true
            }
        }
        if (!opened) hub.say(R.string.no_app)
    }

    Column(Modifier.fillMaxWidth().combinedClickable(role = Role.Button, onLongClick = { menu = true }, onClick = ::open)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = 16.dp, top = 10.dp, end = 6.dp, bottom = 10.dp),
            Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
        ) {
            Tile(if (entry.isFile) fileIcon(entry.name) else if (isAddress(entry.text)) R.drawable.ic_link_simple else R.drawable.ic_text_t)
            Column(Modifier.weight(1f)) {
                Label(if (entry.isFile) entry.name else entry.text, Type.row, lines = if (entry.isFile || isAddress(entry.text)) 1 else 6)
                val now = System.currentTimeMillis()
                val time = entry.time.toLong()
                val day = if (now - time < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now)
                else DateUtils.getRelativeTimeSpanString(time, now, DateUtils.MINUTE_IN_MILLIS)
                val about = listOfNotNull(
                    if (entry.isFile) Formatter.formatShortFileSize(context, size) else null,
                    if (entry.isFile && entry.path == null && done == null) stringResource(R.string.shelf_away) else null,
                    day, entry.from,
                )
                Label(about.joinToString(", "), Type.detail, color = colors.text2, lines = 2)
            }
            if (entry.pinned) Icon(R.drawable.ic_push_pin_fill, 16.dp, colors.accentText, stringResource(R.string.shelf_pinned))
            IconButton(R.drawable.ic_dots_three, stringResource(R.string.more)) { menu = true }
        }
        if (done != null) {
            val part = percent(done, size)
            Bar(part / 100f, stringResource(R.string.percent_done, part), Modifier.padding(68.dp, 0.dp, 16.dp, 10.dp))
        }
    }
    if (menu) ShelfMenu(hub, entry) { menu = false }
    if (asking) Ask(
        stringResource(R.string.large_title, Formatter.formatShortFileSize(context, size)),
        stringResource(R.string.large_hint), stringResource(R.string.download_verb), { hub.fetchShelved(entry) },
    ) { asking = false }
}

@Composable
private fun ShelfMenu(hub: Hub, entry: ShelfEntry, onClose: () -> Unit) {
    val context = LocalContext.current
    val chooser = stringResource(R.string.share)
    val path = entry.path
    var deleting by remember { mutableStateOf(false) }
    if (deleting) {
        return Ask(
            stringResource(R.string.shelf_delete_title), stringResource(R.string.shelf_delete_hint), stringResource(R.string.shelf_delete_yes),
            { hub.removeShelved(entry) }, onClose,
        )
    }
    Sheet(onClose) {
        Label(if (entry.isFile) entry.name else entry.text, Type.heading, Modifier.padding(18.dp, 18.dp, 18.dp, 8.dp), lines = 2)

        @Composable
        fun choice(icon: Int, text: Int, action: () -> Unit) = Line(icon, stringResource(text), null, onClick = { onClose(); action() })

        if (!entry.isFile) {
            choice(R.drawable.ic_copy, R.string.copy) {
                hub.copy(entry.text)
                hub.say(R.string.copied)
            }
        }
        if (path != null) choice(R.drawable.ic_download_simple, R.string.shelf_save) { hub.saveShelved(entry) }
        if (!entry.isFile || path != null) {
            choice(R.drawable.ic_share_network, R.string.share) {
                val send = Intent(Intent.ACTION_SEND)
                if (path != null) {
                    val uri = shelfUri(context, path)
                    send.setType(context.contentResolver.getType(uri) ?: "*/*").putExtra(Intent.EXTRA_STREAM, uri)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                } else {
                    send.setType("text/plain").putExtra(Intent.EXTRA_TEXT, entry.text)
                }
                Notices.open(context, Intent.createChooser(send, chooser))
            }
        }
        choice(if (entry.pinned) R.drawable.ic_push_pin_fill else R.drawable.ic_push_pin, if (entry.pinned) R.string.shelf_unpin else R.string.shelf_pin) {
            hub.pinShelved(entry, !entry.pinned)
        }
        Line(R.drawable.ic_trash, stringResource(R.string.shelf_delete), null, onClick = {
            // A note is quickly written again.
            if (entry.isFile || entry.pinned) {
                deleting = true
            } else {
                onClose()
                hub.removeShelved(entry)
            }
        })
        Box(Modifier.padding(4.dp))
    }
}
