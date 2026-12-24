package io.github.airtwine

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Process
import android.util.Log
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.airtwine_ffi.Listening
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.time.Duration.Companion.seconds

private const val RATE = 48_000
private const val FRAME = 4
/** Little enough for a film, enough for Wi-Fi. */
private const val BUFFER_MS = 60
private const val TRIES = 10

/** Plays on this phone what a computer plays. */
class Speaker(private val context: Context) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val media = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()

    /** Somebody calls, or another app wants to be heard for a moment. */
    @Volatile
    private var quiet = false

    /** Until it is cancelled or the computer stays away. [connect] opens the sound, or throws when that makes no sense. */
    suspend fun run(stop: () -> Unit, connect: suspend () -> Listening?) {
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(media)
            .setOnAudioFocusChangeListener { change ->
                quiet = change < 0
                if (change == AudioManager.AUDIOFOCUS_LOSS) stop()
            }.build()
        // The headphones were pulled out: nobody wants to hear it from the phone then.
        val unplugged = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = stop()
        }
        // The newer one only counts while the screen is on. Android 14 takes the older one for the newer.
        @Suppress("DEPRECATION")
        val mode = if (Build.VERSION.SDK_INT < 34) WifiManager.WIFI_MODE_FULL_HIGH_PERF else WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        val lock = context.getSystemService(WifiManager::class.java).createWifiLock(mode, "airtwine:sound")
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return
        context.registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        lock.acquire()
        var opened: AudioTrack? = null
        try {
            val track = track().also { opened = it }
            track.play()
            thread().use { thread ->
                withContext(thread) {
                    var tries = 0
                    while (tries++ < TRIES) {
                        val sound = connect()
                        if (sound != null) {
                            tries = 0
                            sound.use { play(it, track) }
                        }
                        delay(1.5.seconds)
                    }
                }
            }
        } finally {
            opened?.release()
            lock.release()
            context.unregisterReceiver(unplugged)
            audio.abandonAudioFocusRequest(focus)
        }
    }

    private suspend fun play(sound: Listening, track: AudioTrack) {
        var pieces = 0
        while (true) {
            val piece = sound.next() ?: break
            if (!quiet && track.write(piece, 0, piece.size) < 0) break
            if (pieces++ == 0) Log.i(TAG, "sound from the computer")
        }
        Log.i(TAG, "the sound ended after $pieces pieces, ${track.underrunCount} gaps")
    }

    /** One of its own, because a sound that comes late is a gap. */
    private fun thread() = Executors.newSingleThreadExecutor { work ->
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            work.run()
        }, "sound")
    }.asCoroutineDispatcher()

    private fun track(): AudioTrack {
        val format = AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build()
        val least = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT)
        return AudioTrack.Builder().setAudioAttributes(media).setAudioFormat(format).setTransferMode(AudioTrack.MODE_STREAM)
            .setBufferSizeInBytes(max(least, RATE * FRAME * BUFFER_MS / 1000)).setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY).build()
    }
}
