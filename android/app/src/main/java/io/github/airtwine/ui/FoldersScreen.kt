package io.github.airtwine.ui

import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.airtwine.FolderLock
import io.github.airtwine.Hub
import io.github.airtwine.R
import io.github.airtwine.State
import kotlinx.coroutines.launch
import uniffi.airtwine_ffi.Entry
import uniffi.airtwine_ffi.Listing
import uniffi.airtwine_ffi.Route

/** From here on it should not cost anybody's mobile data by accident. */
const val LARGE = 25uL * 1024uL * 1024uL

private val KINDS = mapOf(
    R.drawable.ic_image to setOf("jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "svg"),
    R.drawable.ic_film_strip to setOf("mp4", "mkv", "avi", "mov", "webm", "wmv"),
    R.drawable.ic_music_notes to setOf("mp3", "flac", "wav", "ogg", "m4a", "opus", "aac"),
)

/** What the computer lets the phone see, behind the lock of the phone. */
@Composable
fun FoldersScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val context = LocalContext.current
    val wanted = state.settings.lockFolders
    var open by remember { mutableStateOf(!wanted || !FolderLock.isShut(context)) }
    LifecycleResumeEffect(wanted) {
        if (wanted && FolderLock.isShut(context)) open = false
        onPauseOrDispose { if (open) FolderLock.left() }
    }
    if (open) return Folders(hub, state, onClose)

    val scope = rememberCoroutineScope()
    val title = stringResource(R.string.folders_lock_title)
    LaunchedEffect(Unit) { if (FolderLock.open(context, title)) open = true }
    Page(stringResource(R.string.folders), onClose) {
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(0.dp), Alignment.CenterHorizontally) {
            Empty(R.string.folders_locked, R.string.folders_locked_hint)
            Button(stringResource(R.string.unlock), accent = true) { scope.launch { if (FolderLock.open(context, title)) open = true } }
        }
    }
}

@Composable
private fun Folders(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val scope = rememberCoroutineScope()
    var path by rememberSaveable(computer.id) { mutableStateOf("") }
    var asking by remember { mutableStateOf<Entry?>(null) }

    fun up() {
        path = path.substringBeforeLast('/', "")
    }

    fun fetch(entry: Entry) {
        scope.launch { hub.say(hub.fetch(computer.id, "$path/${entry.name}")) }
    }

    BackHandler(path.isNotEmpty(), ::up)
    val title = path.substringAfterLast('/').ifEmpty { computer.name }
    Page(title, onClose = { if (path.isEmpty()) onClose() else up() }) {
        // Everything about one folder starts anew with the next one.
        key(computer.id, path) {
            var listing by remember { mutableStateOf<Listing?>(null) }
            var problem by remember { mutableStateOf<Int?>(null) }
            LaunchedEffect(computer.online) {
                if (computer.online) hub.look(computer.id, path).onSuccess { listing = it; problem = null }.onFailure { problem = hub.why(it) }
            }
            val entries = listing?.entries
            when {
                entries == null && !computer.online -> Empty(R.string.remote_away, R.string.remote_away_hint, computer.name)
                entries == null -> problem?.let { Empty(it, null) }
                entries.isEmpty() && path.isEmpty() -> Empty(R.string.no_folders, R.string.no_folders_hint)
                entries.isEmpty() -> Empty(R.string.empty_folder, null)
                else -> Panel(Modifier.weight(1f, fill = false)) {
                    LazyColumn(contentPadding = PaddingValues(vertical = 6.dp)) {
                        items(entries, key = { it.name }) { entry ->
                            Line(icon(entry), entry.name, detail(entry), onClick = {
                                when {
                                    entry.folder -> path = if (path.isEmpty()) entry.name else "$path/${entry.name}"
                                    computer.route != Route.LOCAL && entry.size > LARGE -> asking = entry
                                    else -> fetch(entry)
                                }
                            }) { Icon(if (entry.folder) R.drawable.ic_caret_right else R.drawable.ic_download_simple, 18.dp, colors.text3) }
                        }
                        if (listing?.more == true) item {
                            Label(stringResource(R.string.too_many_files), Type.detail, Modifier.padding(18.dp, 10.dp), color = colors.text2)
                        }
                    }
                }
            }
        }
        val running = state.items.filter { it.incoming && it.progress.active && it.computer == computer.id }
        if (running.isNotEmpty()) Panel {
            for (item in running.take(3)) key(item.id) { ItemLine(hub, item, computer.online) }
        }
    }
    asking?.let { entry ->
        Ask(
            stringResource(R.string.large_title, Formatter.formatShortFileSize(LocalContext.current, entry.size.toLong())),
            stringResource(R.string.large_hint), stringResource(R.string.download_verb), { fetch(entry) },
        ) { asking = null }
    }
}

@Composable
private fun Empty(title: Int, hint: Int?, vararg names: Any) = Column(
    Modifier.fillMaxWidth().padding(34.dp, 90.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
) {
    Label(stringResource(title, *names), Type.device, align = TextAlign.Center)
    if (hint != null) Label(stringResource(hint), Type.body, color = colors.text2, align = TextAlign.Center)
}

private fun icon(entry: Entry): Int {
    if (entry.folder) return R.drawable.ic_folder
    val ending = entry.name.substringAfterLast('.', "").lowercase()
    return KINDS.entries.find { ending in it.value }?.key ?: R.drawable.ic_file
}

@Composable
private fun detail(entry: Entry): String? {
    if (entry.modified == 0uL) return null
    val context = LocalContext.current
    val flags = DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_ABBREV_MONTH
    val day = DateUtils.formatDateTime(context, entry.modified.toLong(), flags)
    return if (entry.folder) day else "${Formatter.formatShortFileSize(context, entry.size.toLong())}, $day"
}
