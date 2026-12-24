package io.github.airtwine

import android.app.Notification
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.VolumeProvider
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import uniffi.airtwine_ffi.MediaAction
import uniffi.airtwine_ffi.Player

/** Something paused this long ago is not worth a place on the lock screen. */
private const val FORGOTTEN = 10 * 60_000L

/** What plays on a computer, for the screen. [covers] are by the id of the picture. */
data class Shown(val computer: String, val name: String, val playing: Playing, val covers: Map<ULong, Bitmap>) {
    val player get() = playing.media.players.first()
    val cover get() = covers[player.coverId]
    val volume get() = playing.media.volume?.toInt()
}

/** Shows what plays on the computer like any music app, on the lock screen too. Main thread only. */
class ComputerMedia(private val context: Context, private val ask: (Shown, MediaAction, Long) -> Unit) {
    private val handler = Handler(Looper.getMainLooper())
    private var session: MediaSession? = null
    private var volume: Volume? = null
    private var current: Shown? = null
    /** The person wiped it away. It comes back when something plays again. */
    private var wiped = false
    private val forget = Runnable { close() }

    private inner class Volume(val computer: String, now: Int) : VolumeProvider(VOLUME_CONTROL_ABSOLUTE, 100, now) {
        override fun onSetVolumeTo(volume: Int) {
            currentVolume = volume
            send(MediaAction.VOLUME, volume.toLong())
        }

        override fun onAdjustVolume(direction: Int) {
            if (direction != 0) onSetVolumeTo((currentVolume + direction * 4).coerceIn(0, 100))
        }
    }

    private val controls = object : MediaSession.Callback() {
        override fun onPlay() = send(MediaAction.PLAY)
        override fun onPause() = send(MediaAction.PAUSE)
        override fun onSkipToNext() = send(MediaAction.NEXT)
        override fun onSkipToPrevious() = send(MediaAction.PREVIOUS)
        override fun onSeekTo(position: Long) = send(MediaAction.SEEK, position)
        override fun onStop() = send(MediaAction.PAUSE)
    }

    fun send(action: MediaAction, value: Long = 0) {
        current?.let { ask(it, action, value) }
    }

    fun wipe() {
        wiped = true
        close()
    }

    fun show(now: Shown?) {
        val player = now?.player
        if (player == null) {
            wiped = false
            return close()
        }
        if (player.playing) wiped = false
        // What was paused before this phone heard of it is nobody's business either.
        if (wiped || session == null && !player.playing) return
        current = now
        handler.removeCallbacks(forget)
        if (!player.playing) handler.postDelayed(forget, FORGOTTEN)
        val session = session ?: MediaSession(context, "computer").also {
            it.setCallback(controls, handler)
            session = it
        }
        describe(session, now, player)
        session.isActive = true
        Notices.media(context, now, session.sessionToken)
    }

    private fun describe(session: MediaSession, now: Shown, player: Player) {
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, player.title.ifEmpty { player.app })
                .putString(MediaMetadata.METADATA_KEY_ARTIST, player.artist.ifEmpty { player.app })
                .putLong(MediaMetadata.METADATA_KEY_DURATION, player.duration.toLong().takeIf { it > 0 } ?: -1)
                .apply { now.cover?.let { putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) } }
                .build(),
        )
        var actions = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE
        if (player.canNext) actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
        if (player.canPrevious) actions = actions or PlaybackState.ACTION_SKIP_TO_PREVIOUS
        if (player.canSeek) actions = actions or PlaybackState.ACTION_SEEK_TO
        val state = if (player.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED
        session.setPlaybackState(
            PlaybackState.Builder().setActions(actions)
                .setState(state, now.playing.position(player), if (player.playing) 1f else 0f, SystemClock.elapsedRealtime())
                .build(),
        )
        val level = now.volume ?: return
        val known = volume
        if (known?.computer == now.computer) {
            if (known.currentVolume != level) known.currentVolume = level
        } else {
            volume = Volume(now.computer, level).also(session::setPlaybackToRemote)
        }
    }

    private fun close() {
        handler.removeCallbacks(forget)
        current = null
        volume = null
        session?.release()
        session = null
        Notices.mediaOver(context)
    }
}

/** The buttons of the notification, on versions of Android that do not take them from the session. */
class MediaReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val media = context.app.hub.computerMedia
        when (val name = intent.action) {
            WIPE, null -> media.wipe()
            else -> media.send(MediaAction.valueOf(name))
        }
    }

    companion object {
        const val WIPE = "WIPE"
    }
}
