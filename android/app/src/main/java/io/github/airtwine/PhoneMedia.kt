package io.github.airtwine

import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import uniffi.airtwine_ffi.Media
import uniffi.airtwine_ffi.MediaAction
import uniffi.airtwine_ffi.Player
import java.io.ByteArrayOutputStream
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

private const val CALM = 150L
private const val COVER = 320
private const val MOST_PLAYERS = 6
private val PLAYING = setOf(PlaybackState.STATE_PLAYING, PlaybackState.STATE_BUFFERING, PlaybackState.STATE_CONNECTING)

/** What plays when, so that nobody has to be told that time goes by. */
class Playing(val media: Media, private val at: Long = SystemClock.elapsedRealtime()) {
    fun position(player: Player): Long {
        val gone = if (player.playing) SystemClock.elapsedRealtime() - at else 0
        val now = player.position.toLong() + gone
        return if (player.duration > 0u) now.coerceAtMost(player.duration.toLong()) else now
    }

    /** The same, as it is by now. */
    fun aged() = media.copy(players = media.players.map { it.copy(position = position(it).toULong()) })

    /** Whether [now] is something else than the same song going on. */
    fun differs(now: Media): Boolean {
        fun still(media: Media) = media.players.map { it.copy(position = 0u, cover = ByteArray(0)).toString() } to media.volume
        return still(media) != still(now) || media.players.zip(now.players).any { (old, new) -> abs(position(old) - new.position.toLong()) > 2000 }
    }
}

/** The music apps of this phone. Android shows them only to apps that may read notifications. */
class PhoneMedia(private val context: Context, private val onChange: (Media) -> Unit) {
    private val handler = Handler(Looper.getMainLooper())
    private val manager = context.getSystemService(MediaSessionManager::class.java)
    private val audio = context.getSystemService(AudioManager::class.java)
    private val watched = LinkedHashMap<String, Watched>()
    private var last: Playing? = null
    private var on = false

    private inner class Watched(val controller: MediaController) : MediaController.Callback() {
        /** The picture and what it was made from. */
        var picture: Pair<Bitmap, ByteArray>? = null

        override fun onPlaybackStateChanged(state: PlaybackState?) = soon()
        override fun onMetadataChanged(metadata: MediaMetadata?) = soon()
        override fun onSessionDestroyed() = soon()
    }

    private val sessions = MediaSessionManager.OnActiveSessionsChangedListener { watch(it.orEmpty()) }
    private val volume = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = soon()
    }
    private val look = Runnable { look() }

    /** Any thread may call this. */
    fun set(wanted: Boolean) {
        handler.post { if (wanted) start() else stop() }
    }

    private fun start() {
        if (on) return
        val me = ComponentName(context, NoticeListener::class.java)
        try {
            manager.addOnActiveSessionsChangedListener(sessions, me, handler)
            on = true
            // Not documented, but it has been there in every version of Android.
            ContextCompat.registerReceiver(context, volume, IntentFilter("android.media.VOLUME_CHANGED_ACTION"), ContextCompat.RECEIVER_EXPORTED)
            watch(manager.getActiveSessions(me))
        } catch (err: SecurityException) {
            Log.i(TAG, "music cannot be seen: ${err.message}")
        }
    }

    private fun stop() {
        if (!on) return
        on = false
        manager.removeOnActiveSessionsChangedListener(sessions)
        context.unregisterReceiver(volume)
        watch(emptyList())
        handler.removeCallbacks(look)
        last = null
        onChange(Media(emptyList(), null))
    }

    private fun watch(now: List<MediaController>) {
        val wanted = now.filter { it.packageName != context.packageName }.associateBy { "${it.packageName} ${it.sessionToken.hashCode()}" }
        for ((id, old) in watched.toMap()) {
            if (id !in wanted) {
                old.controller.unregisterCallback(old)
                watched.remove(id)
            }
        }
        for ((id, controller) in wanted) {
            watched.getOrPut(id) { Watched(controller).also { controller.registerCallback(it, handler) } }
        }
        soon()
    }

    private fun soon() {
        if (!on) return
        handler.removeCallbacks(look)
        handler.postDelayed(look, CALM)
    }

    private fun look() {
        val players = watched.mapNotNull { (id, one) -> player(id, one) }.sortedByDescending { it.playing }.take(MOST_PLAYERS)
        val most = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        val now = Media(players, (audio.getStreamVolume(AudioManager.STREAM_MUSIC) * 100f / most).roundToInt().toUInt())
        if (last?.differs(now) == false) return
        last = Playing(now)
        onChange(now)
    }

    private fun player(id: String, one: Watched): Player? {
        val state = one.controller.playbackState ?: return null
        val about = one.controller.metadata ?: return null
        if (state.state == PlaybackState.STATE_NONE || state.state == PlaybackState.STATE_ERROR || state.state == PlaybackState.STATE_STOPPED) return null
        fun text(vararg keys: String) = keys.firstNotNullOfOrNull { about.getText(it)?.toString()?.takeIf(String::isNotBlank) }.orEmpty().take(300)
        val title = text(MediaMetadata.METADATA_KEY_TITLE, MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
        val artist = text(MediaMetadata.METADATA_KEY_ARTIST, MediaMetadata.METADATA_KEY_ALBUM_ARTIST, MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE)
        if (title.isEmpty() && artist.isEmpty()) return null
        val playing = state.state in PLAYING
        val gone = if (state.state == PlaybackState.STATE_PLAYING) SystemClock.elapsedRealtime() - state.lastPositionUpdateTime else 0
        val duration = max(about.getLong(MediaMetadata.METADATA_KEY_DURATION), 0)
        val position = max(state.position + (gone * state.playbackSpeed).toLong(), 0).let { if (duration > 0) it.coerceAtMost(duration) else it }
        val cover = cover(one, about)
        fun can(action: Long) = state.actions and action != 0L
        return Player(
            id = id,
            app = nameOf(one.controller.packageName),
            title = title,
            artist = artist,
            playing = playing,
            position = position.toULong(),
            duration = duration.toULong(),
            canSeek = duration > 0 && can(PlaybackState.ACTION_SEEK_TO),
            canNext = can(PlaybackState.ACTION_SKIP_TO_NEXT),
            canPrevious = can(PlaybackState.ACTION_SKIP_TO_PREVIOUS),
            coverId = if (cover.isEmpty()) 0u else (cover.contentHashCode().toLong() and 0xffffffff or 0x100000000).toULong(),
            cover = cover,
        )
    }

    private fun cover(one: Watched, about: MediaMetadata): ByteArray {
        val bitmap = listOf(MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_ALBUM_ART, MediaMetadata.METADATA_KEY_DISPLAY_ICON)
            .firstNotNullOfOrNull(about::getBitmap) ?: return ByteArray(0)
        one.picture?.takeIf { it.first.sameAs(bitmap) }?.let { return it.second }
        val scale = (COVER.toFloat() / max(bitmap.width, bitmap.height)).coerceAtMost(1f)
        val out = ByteArrayOutputStream()
        val small = Bitmap.createScaledBitmap(bitmap, (bitmap.width * scale).toInt().coerceAtLeast(1), (bitmap.height * scale).toInt().coerceAtLeast(1), true)
        small.compress(Bitmap.CompressFormat.JPEG, 85, out)
        return out.toByteArray().also { one.picture = bitmap to it }
    }

    private fun nameOf(app: String) = runCatching {
        context.packageManager.run { getApplicationInfo(app, 0).loadLabel(this).toString() }
    }.getOrDefault(app)

    fun command(player: String, action: MediaAction, value: Long) {
        handler.post {
            if (action == MediaAction.VOLUME) {
                val most = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                val level = (value.coerceIn(0, 100) * most / 100f).roundToInt()
                try {
                    audio.setStreamVolume(AudioManager.STREAM_MUSIC, level, 0)
                } catch (err: SecurityException) {
                    Log.w(TAG, "the volume cannot be changed now", err)
                }
                return@post
            }
            val controls = watched[player]?.controller?.transportControls ?: return@post
            when (action) {
                MediaAction.PLAY -> controls.play()
                MediaAction.PAUSE -> controls.pause()
                MediaAction.NEXT -> controls.skipToNext()
                MediaAction.PREVIOUS -> controls.skipToPrevious()
                MediaAction.SEEK -> controls.seekTo(value)
                MediaAction.VOLUME -> Unit
            }
        }
    }
}
