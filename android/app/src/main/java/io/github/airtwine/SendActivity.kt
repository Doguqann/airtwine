package io.github.airtwine

import android.content.Context
import android.app.PendingIntent
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.annotation.StringRes
import androidx.lifecycle.lifecycleScope
import io.github.airtwine.ui.AirtwineTheme
import io.github.airtwine.ui.ComputerPicker
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import uniffi.airtwine_ffi.Computer
import uniffi.airtwine_ffi.LinkException

/** Has no screen of its own unless there are several computers to choose from. */
abstract class QuickActivity : ComponentActivity() {
    override fun attachBaseContext(base: Context) = super.attachBaseContext(Language.wrap(base))

    /** `null` when there is none or the person changed their mind. */
    protected suspend fun chooseComputer(): Computer? {
        val computers = try {
            app.hub.link().computers()
        } catch (err: LinkException) {
            Log.w(TAG, "cannot open the link", err)
            tell(R.string.failed)
            return null
        }
        if (computers.isEmpty()) {
            startActivity(Intent(this, MainActivity::class.java))
            return null
        }
        LinkService.start(this)
        if (computers.size == 1) return computers[0]
        val chosen = CompletableDeferred<Computer?>()
        setContent {
            AirtwineTheme(app.hub.state.value.settings.look) {
                ComputerPicker(computers, onPick = { chosen.complete(it) }, onClose = { chosen.complete(null) })
            }
        }
        return chosen.await()
    }

    protected fun tell(@StringRes message: Int) = Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()

    protected suspend fun sendText(computer: Computer, text: String) = tell(app.hub.sendText(computer.id, text))

    protected suspend fun sendFiles(computer: Computer, uris: List<Uri>, clipboard: Boolean = false) {
        // The other app lets this screen read the files, so they are opened before it closes.
        val files = applicationContext.openAll(uris)
        app.hub.sendFiles(computer.id, files, clipboard)
        tell(
            when {
                files.size < uris.size -> R.string.cannot_read
                computer.online -> R.string.sending_started
                else -> R.string.queued
            },
        )
    }
}

/** The share menu, and the menu that appears after selecting text. */
open class SendActivity : QuickActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        lifecycleScope.launch {
            send()
            finish()
        }
    }

    private suspend fun send() {
        val uris = uris()
        val text = (intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT) ?: intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
            ?.toString().orEmpty()
        if (uris.isEmpty() && text.isBlank()) return tell(R.string.nothing_to_send)
        // Many apps share a page as its title followed by the address.
        val last = text.trim().substringAfterLast(' ').substringAfterLast('\n')
        val shared = intent.action == Intent.ACTION_SEND
        deliver(uris, if (shared && isAddress(last)) last else text)
    }

    /** Either files or a text. */
    protected open suspend fun deliver(uris: List<Uri>, text: String) {
        val computer = chooseComputer() ?: return
        if (uris.isNotEmpty()) sendFiles(computer, uris) else sendText(computer, text)
    }

    @Suppress("DEPRECATION")
    private fun uris(): List<Uri> = when (intent.action) {
        Intent.ACTION_SEND -> listOfNotNull(intent.getParcelableExtra(Intent.EXTRA_STREAM))
        Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        else -> emptyList()
    }
}

/** The share menu too, but for the box that all devices have in common. */
class ShelfActivity : SendActivity() {
    override suspend fun deliver(uris: List<Uri>, text: String) {
        if (uris.isEmpty()) {
            if (app.hub.shelveNote(text)) tell(R.string.shelved)
            return
        }
        val files = applicationContext.openAll(uris)
        app.hub.shelveFiles(files)
        tell(if (files.size < uris.size) R.string.cannot_read else R.string.shelved)
    }
}

/** Android shows the clipboard only to the app in front, so this one steps in front for a moment. */
class ClipboardActivity : QuickActivity() {
    private var started = false

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || started) return
        started = true
        lifecycleScope.launch {
            send()
            finish()
        }
    }

    private suspend fun send() {
        when (val copied = readClipboard()) {
            Copied.Nothing -> tell(R.string.clipboard_empty)
            Copied.Private -> tell(R.string.clipboard_private)
            is Copied.Text -> chooseComputer()?.let { sendText(it, copied.text) }
            is Copied.File -> chooseComputer()?.let { sendFiles(it, listOf(copied.uri), clipboard = true) }
        }
    }
}

sealed interface Copied {
    data object Nothing : Copied
    data object Private : Copied
    data class Text(val text: String) : Copied
    data class File(val uri: Uri) : Copied
}

/** Works only while a screen of this app has the focus. */
fun android.content.Context.readClipboard(): Copied {
    val clip = getSystemService(ClipboardManager::class.java).primaryClip ?: return Copied.Nothing
    if (clip.itemCount == 0) return Copied.Nothing
    // Set by password managers. The constant is new, older versions of Android know it by name too.
    val sensitive = if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE"
    if (clip.description.extras?.getBoolean(sensitive) == true) return Copied.Private
    val item = clip.getItemAt(0)
    val text = item.text?.toString()
    if (!text.isNullOrEmpty()) return Copied.Text(text)
    item.uri?.let { return Copied.File(it) }
    return Copied.Nothing
}

/** "Send clipboard" in the quick settings. */
class ClipboardTile : TileService() {
    override fun onStartListening() {
        qsTile?.apply {
            state = if (app.hub.hasDevices) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE
            updateTile()
        }
    }

    override fun onClick() {
        if (isLocked) unlockAndRun(::open) else open()
    }

    private fun open() {
        val intent = Intent(this, ClipboardActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
        } else {
            @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated")
            startActivityAndCollapse(intent)
        }
    }
}
