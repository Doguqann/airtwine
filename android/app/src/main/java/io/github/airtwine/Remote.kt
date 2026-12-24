package io.github.airtwine

import android.content.Context
import android.net.wifi.WifiManager
import android.os.VibrationEffect
import android.os.Vibrator
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import uniffi.airtwine_ffi.Control
import uniffi.airtwine_ffi.LinkException
import uniffi.airtwine_ffi.MouseButton
import java.util.Locale
import kotlin.time.Duration.Companion.seconds

/** The numbers that Windows has for its keys. */
object Keys {
    const val BACK = 0x08
    const val TAB = 0x09
    const val ENTER = 0x0D
    const val SHIFT = 0x10
    const val CTRL = 0x11
    const val ALT = 0x12
    const val ESCAPE = 0x1B
    const val PAGE_UP = 0x21
    const val PAGE_DOWN = 0x22
    const val END = 0x23
    const val HOME = 0x24
    const val LEFT = 0x25
    const val UP = 0x26
    const val RIGHT = 0x27
    const val DOWN = 0x28
    const val DELETE = 0x2E
    const val B = 0x42
    const val D = 0x44
    const val WIN = 0x5B
    const val F1 = 0x70
    const val F5 = 0x74
}

enum class Access { CONNECTING, ASKING, READY, OLD }

/** This phone as mouse, keyboard and pointer, for as long as the screen for it is open. */
class Remote(private val hub: Hub, private val computer: String) {
    var access by mutableStateOf(Access.CONNECTING)
        private set

    @Volatile
    private var control: Control? = null
    private val lost = Channel<Unit>(1, BufferOverflow.DROP_OLDEST)

    /** Stays connected until it is cancelled. Then everything that is held down is let go. */
    suspend fun run(context: Context) {
        // Without it the Wi-Fi naps between two packets and the pointer stutters.
        val lock = context.getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "airtwine:remote")
        lock.acquire()
        try {
            while (true) {
                access = try {
                    lost.tryReceive()
                    control = hub.link().control(computer)
                    Access.READY
                } catch (err: LinkException) {
                    Log.i(TAG, "no control: ${err::class.simpleName}")
                    when (err) {
                        is LinkException.NotAllowed -> Access.ASKING
                        is LinkException.Unsupported -> Access.OLD
                        else -> Access.CONNECTING
                    }
                }
                if (access == Access.READY) lost.receive() else delay(1.5.seconds)
                close()
            }
        } finally {
            close()
            access = Access.CONNECTING
            lock.release()
        }
    }

    private fun close() {
        val old = control
        control = null
        old?.close()
    }

    private inline fun send(what: Control.() -> Boolean) {
        val sent = try {
            control?.what()
        } catch (_: IllegalStateException) {
            // Closed in this very moment.
            null
        }
        if (sent == false) lost.trySend(Unit)
    }

    fun move(x: Float, y: Float) = send { moveBy(x, y) }
    fun scroll(x: Float, y: Float) = send { scroll(x, y) }
    fun button(which: MouseButton, down: Boolean) = send { button(which, down) }
    fun click(which: MouseButton) {
        button(which, true)
        button(which, false)
    }

    fun key(code: Int, down: Boolean) = send { key(code.toUInt(), down) }
    fun press(vararg keys: Int) {
        for (code in keys) key(code, true)
        for (code in keys.reversed()) key(code, false)
    }

    fun write(erase: Int, text: String) = send { write(erase.toUInt(), text) }
    fun point(x: Float, y: Float) = send { point(x, y) }
    fun pointEnd() = send { pointEnd() }
}

/** What has to change on the computer so that `old` becomes `new`: letters to take away, and what comes then. */
fun difference(old: String, new: String): Pair<Int, String> {
    var same = old.commonPrefixWith(new).length
    // Never between the two halves of one sign.
    if (same > 0 && old[same - 1].isHighSurrogate()) same--
    return old.codePointCount(same, old.length) to new.substring(same)
}

/** The key for a letter or a digit, for shortcuts such as Ctrl and C. */
fun keyFor(letter: Char): Int? {
    val plain = when (letter) {
        'ı', 'İ' -> 'I'
        else -> letter.toString().uppercase(Locale.ROOT).first()
    }
    return plain.code.takeIf { plain in 'A'..'Z' || plain in '0'..'9' || plain == ' ' }
}

fun buzz(context: Context, long: Boolean) {
    val length = if (long) 600L else 250L
    context.getSystemService(Vibrator::class.java).vibrate(VibrationEffect.createOneShot(length, VibrationEffect.DEFAULT_AMPLITUDE))
}
