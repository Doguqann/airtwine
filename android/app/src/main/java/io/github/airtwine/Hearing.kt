package io.github.airtwine

import android.os.Process
import android.util.Log
import uniffi.airtwine_ffi.Listening
import java.io.Closeable
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

private const val SECOND_NS = 1_000_000_000L

/** What one computer plays, as long as the connection lasts. A thread of its own takes it in. */
class Hearing(private val listening: Listening, far: Boolean) : Closeable {
    private val playout = Playout(far)
    private var gone = false

    @Volatile
    var ended = false
        private set

    /** How loud the computer is, up to 1. */
    @Volatile
    var volume = 1f
        private set

    /** What has to be added to the clock here to get the one of the computer, both in nanoseconds. */
    @Volatile
    private var ahead: Long? = null

    init {
        thread(name = "hearing", priority = Thread.MAX_PRIORITY) {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            try {
                receive()
            } finally {
                ended = true
                synchronized(this) {
                    gone = true
                    listening.close()
                }
            }
        }
    }

    private fun receive() {
        var timed = 0L
        var count = 0
        while (true) {
            val piece = listening.next() ?: break
            if (count++ == 0) Log.i(TAG, "sound from the computer")
            val samples = ShortArray(piece.samples.size / 2)
            ByteBuffer.wrap(piece.samples).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(samples)
            val now = System.nanoTime()
            val missing = playout.put(piece.number, Packet(piece.first, piece.time, samples), now)
            if (missing.isNotEmpty()) listening.askAgain(missing)
            volume = piece.volume
            // An older program on the computer does not tell the time.
            if (piece.time != 0L && (ahead == null || now - timed > SECOND_NS)) {
                timed = now
                ahead = listening.clock()?.let { it * 100 - System.nanoTime() }
            }
        }
        Log.i(TAG, "the sound ended after $count pieces: $playout")
    }

    /** See [Playout.take]. The time is in nanoseconds on the clock of this phone, 0 when it is not known. */
    fun take(out: ShortArray, patience: Long): Long {
        val time = playout.take(out, patience)
        return ahead?.let { time * 100 - it }?.takeIf { time != 0L } ?: 0
    }

    override fun toString() = playout.toString()

    override fun close() = synchronized(this) {
        if (!gone) listening.end()
    }
}
