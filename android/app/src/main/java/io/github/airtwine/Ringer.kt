package io.github.airtwine

import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.net.Uri
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.IOException
import kotlin.time.Duration.Companion.minutes

private val LONGEST = 2.minutes

/** Makes the phone loud enough to be found, also in silent mode: it counts as an alarm. */
class Ringer(private val app: App) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val store = Store(app)
    private val audio = app.getSystemService(AudioManager::class.java)
    private val vibrator = if (Build.VERSION.SDK_INT >= 31) {
        app.getSystemService(VibratorManager::class.java).defaultVibrator
    } else {
        @Suppress("DEPRECATION")
        app.getSystemService(Vibrator::class.java)
    }
    private val asAlarm = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_ALARM)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()
    private var player: MediaPlayer? = null
    private var limit: Job? = null

    init {
        // The app died while it was ringing.
        restoreVolume()
    }

    @Synchronized
    fun start(computer: String) {
        limit?.cancel()
        limit = scope.launch {
            delay(LONGEST)
            app.hub.stopRinging(tell = true)
        }
        // The open screen turns into the big button by itself.
        if (!app.hub.visible) Notices.ring(app, computer)
        if (player != null) return
        player = listOf(RingtoneManager.TYPE_RINGTONE, RingtoneManager.TYPE_ALARM, RingtoneManager.TYPE_NOTIFICATION)
            .firstNotNullOfOrNull { type -> RingtoneManager.getDefaultUri(type)?.let(::play) }
        if (player != null) {
            if (store.volumeBefore == null) store.volumeBefore = audio.getStreamVolume(AudioManager.STREAM_ALARM)
            setVolume(audio.getStreamMaxVolume(AudioManager.STREAM_ALARM))
        }
        vibrator.vibrate(VibrationEffect.createWaveform(longArrayOf(0, 600, 400), 0), asAlarm)
    }

    @Synchronized
    fun stop() {
        limit?.cancel()
        player?.release()
        player = null
        vibrator.cancel()
        restoreVolume()
        Notices.ringingOver(app)
    }

    private fun play(sound: Uri): MediaPlayer? {
        val player = MediaPlayer()
        return try {
            player.apply {
                setAudioAttributes(asAlarm)
                setDataSource(app, sound)
                isLooping = true
                prepare()
                start()
            }
        } catch (err: IOException) {
            Log.w(TAG, "cannot play $sound", err)
            player.release()
            null
        } catch (err: RuntimeException) {
            Log.w(TAG, "cannot play $sound", err)
            player.release()
            null
        }
    }

    private fun restoreVolume() {
        store.volumeBefore?.let {
            setVolume(it)
            store.volumeBefore = null
        }
    }

    private fun setVolume(volume: Int) = try {
        audio.setStreamVolume(AudioManager.STREAM_ALARM, volume, 0)
    } catch (err: SecurityException) {
        // Do not disturb can forbid it. It still rings, only quieter.
        Log.w(TAG, "volume not changed", err)
    }
}
