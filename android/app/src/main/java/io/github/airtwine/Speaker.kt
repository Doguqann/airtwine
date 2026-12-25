package io.github.airtwine

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Process
import android.util.Log
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors
import kotlin.coroutines.coroutineContext
import kotlin.math.max
import kotlin.time.Duration.Companion.seconds

private const val TRIES = 10

/** Plays on this phone what a computer plays. */
class Speaker(private val context: Context) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val media = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()

    /** Somebody calls, or another app wants to be heard for a moment. */
    @Volatile
    private var quiet = false

    /** Until it is cancelled or the computer stays away. [connect] opens the sound, or throws when that makes no sense. */
    suspend fun run(stop: () -> Unit, connect: suspend () -> Hearing?) {
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(media)
            .setOnAudioFocusChangeListener { change ->
                quiet = change < 0
                if (change == AudioManager.AUDIOFOCUS_LOSS) stop()
            }.build()
        // The headphones were pulled out: nobody wants to hear it from the phone then.
        val unplugged = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = stop()
        }
        // The newer one only counts while the screen is on, and losing it then holds up the sound for a second or two.
        // Android 14 takes the older one for the newer.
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

    private suspend fun play(sound: Hearing, track: AudioTrack) {
        // What the phone takes at once.
        val burst = (audio.getProperty(AudioManager.PROPERTY_OUTPUT_FRAMES_PER_BUFFER)?.toIntOrNull() ?: 0).coerceIn(2 * MS, 10 * MS)
        var ready = track.setBufferSizeInFrames(burst * 2)
        Log.i(TAG, "takes $burst, keeps $ready of ${track.bufferCapacityInFrames}, ${track.performanceMode}")
        val piece = ShortArray(burst * 2)
        val stamp = AudioTimestamp()
        var written = track.playbackHeadPosition.toLong()
        var late = track.underrunCount
        var rounds = 0
        var delay = 0.0
        var delays = 0
        var volume = -1f
        while (!sound.ended) {
            coroutineContext.ensureActive()
            val time = sound.take(piece, max(0, ready - 2 * burst) * 1_000_000_000L / RATE)
            if (quiet) piece.fill(0)
            if (sound.volume != volume) {
                volume = sound.volume
                track.setVolume(volume)
            }
            if (track.write(piece, 0, piece.size) < 0) break
            // At the start it is late anyway.
            if (++rounds == 100) late = track.underrunCount
            if (rounds > 100 && track.underrunCount > late) {
                late = track.underrunCount
                if (ready < burst * 4) ready = track.setBufferSizeInFrames(ready + burst)
            }
            if (rounds % 20 == 0 && time != 0L && track.getTimestamp(stamp)) {
                delay += stamp.nanoTime + (written - stamp.framePosition) * 1_000_000_000.0 / RATE - time
                delays++
            }
            written += burst
            // Every ten seconds.
            if (rounds % (10 * RATE / burst) == 0) {
                if (delays > 0) Log.i(TAG, "%.1f ms, phone keeps %d ms, %d late, %s".format(delay / delays / 1_000_000, ready / MS, late, sound))
                delay = 0.0
                delays = 0
            }
        }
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
            .setBufferSizeInBytes(least).setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY).build()
            .apply { if (Build.VERSION.SDK_INT >= 31) setStartThresholdInFrames(1) }
    }
}
