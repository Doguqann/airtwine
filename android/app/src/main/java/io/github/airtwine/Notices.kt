package io.github.airtwine

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.media.session.MediaSession
import android.net.Uri
import android.provider.Settings
import android.util.Log
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import uniffi.airtwine_ffi.Computer
import uniffi.airtwine_ffi.MediaAction
import java.text.NumberFormat

/** What the permanent notification says. */
data class LinkNotice(val computer: String?, val online: Boolean, val file: String?, val incoming: Boolean, val percent: Int) {
    companion object {
        fun of(state: State): LinkNotice {
            val file = state.items.find { it.progress == Progress.RUNNING }
            return LinkNotice(
                computer = (state.computers.find { it.online } ?: state.computer)?.name,
                online = state.computers.any { it.online },
                file = file?.text,
                incoming = file?.incoming == true,
                percent = file?.let { percent(it.done, it.size) } ?: 0,
            )
        }
    }
}

fun percent(done: Long, size: Long) = if (size <= 0) 100 else (done * 100 / size).toInt().coerceIn(0, 100)

object Notices {
    const val LINK = 1
    private const val RING = 2
    private const val ADDRESS = 3
    private const val MEDIA = 4
    private const val BATTERY = 5
    private const val CHANNEL_MEDIA = "media"
    private const val CHANNEL_BATTERY = "battery"
    private const val CHANNEL_LINK = "link"
    private const val CHANNEL_RECEIVED = "received"
    private const val CHANNEL_RING = "ring"
    const val STOP_RINGING = "io.github.airtwine.STOP_RINGING"

    fun createChannels(context: Context) {
        fun channel(id: String, @StringRes name: Int, importance: Int) =
            NotificationChannel(id, context.getString(name), importance).apply { setShowBadge(false) }

        val link = channel(CHANNEL_LINK, R.string.channel_link, NotificationManager.IMPORTANCE_LOW)
        val received = channel(CHANNEL_RECEIVED, R.string.channel_received, NotificationManager.IMPORTANCE_HIGH)
        val ring = channel(CHANNEL_RING, R.string.channel_ring, NotificationManager.IMPORTANCE_HIGH).apply {
            // The ringing itself comes from Ringer, which is louder and works in silent mode.
            setSound(null, null)
            enableVibration(false)
            lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        val media = channel(CHANNEL_MEDIA, R.string.channel_media, NotificationManager.IMPORTANCE_LOW).apply {
            lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        val battery = channel(CHANNEL_BATTERY, R.string.channel_battery, NotificationManager.IMPORTANCE_DEFAULT)
        manager(context).createNotificationChannels(listOf(link, received, ring, media, battery))
    }

    private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

    private fun builder(context: Context, channel: String, @DrawableRes icon: Int) =
        Notification.Builder(context, channel)
            .setSmallIcon(icon)
            .setColor(context.getColor(R.color.accent))
            .setAutoCancel(true)

    private fun screen(context: Context, intent: Intent, code: Int = 0) =
        PendingIntent.getActivity(context, code, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    // ---- The permanent one ----

    fun link(context: Context, notice: LinkNotice): Notification {
        val title = when {
            notice.computer == null -> context.getString(R.string.app_name)
            notice.online -> context.getString(R.string.notice_online, notice.computer)
            else -> context.getString(R.string.notice_offline, notice.computer)
        }
        val clipboard = Notification.Action.Builder(
            Icon.createWithResource(context, R.drawable.ic_clipboard_text),
            context.getString(R.string.send_clipboard),
            screen(context, Intent(context, ClipboardActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)),
        ).build()
        return builder(context, CHANNEL_LINK, R.drawable.ic_devices_fill)
            .setContentTitle(title)
            .setContentIntent(screen(context, Intent(context, MainActivity::class.java)))
            .setOngoing(true)
            .setAutoCancel(false)
            .setShowWhen(false)
            .setLocalOnly(true)
            .addAction(clipboard)
            .apply {
                if (notice.file != null) {
                    setContentText(context.getString(if (notice.incoming) R.string.receiving else R.string.sending, notice.file))
                    setSubText(NumberFormat.getPercentInstance().format(notice.percent / 100.0))
                    setProgress(100, notice.percent, false)
                }
            }
            .build()
    }

    fun linkOver(context: Context) = manager(context).cancel(LINK)

    fun updateLink(context: Context, notice: LinkNotice) = manager(context).notify(LINK, link(context, notice))

    // ---- What arrives ----

    /** Opens the page at once where Android allows it, otherwise asks for one tap. */
    fun link(context: Context, address: String, visible: Boolean) {
        if (!isAddress(address)) return
        val view = Intent(Intent.ACTION_VIEW, Uri.parse(address)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (visible || Settings.canDrawOverlays(context)) {
            if (open(context, view)) return
        }
        val notification = builder(context, CHANNEL_RECEIVED, R.drawable.ic_link_simple)
            .setContentTitle(context.getString(R.string.notice_link))
            .setContentText(address)
            .setContentIntent(screen(context, view, address.hashCode()))
            .build()
        manager(context).notify(address, ADDRESS, notification)
    }

    fun file(context: Context, id: String, name: String, computer: String, uri: Uri?) {
        val open = if (uri != null) viewFile(context, uri) else Intent(context, MainActivity::class.java)
        val notification = builder(context, CHANNEL_RECEIVED, R.drawable.ic_file)
            .setContentTitle(name)
            .setContentText(context.getString(R.string.notice_file, computer))
            .setContentIntent(screen(context, open, id.hashCode()))
            .build()
        manager(context).notify(id, ADDRESS, notification)
    }

    fun viewFile(context: Context, uri: Uri): Intent =
        Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, context.contentResolver.getType(uri) ?: "application/octet-stream")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)

    fun open(context: Context, intent: Intent): Boolean = try {
        context.startActivity(intent)
        true
    } catch (err: RuntimeException) {
        // No app for it, or one that refuses.
        Log.w(TAG, "cannot open", err)
        false
    }

    // ---- About the computer ----

    fun media(context: Context, shown: Shown, token: MediaSession.Token) {
        val player = shown.player
        fun does(what: String) = PendingIntent.getBroadcast(
            context, 0, Intent(what, null, context, MediaReceiver::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        fun button(@DrawableRes icon: Int, @StringRes name: Int, action: MediaAction) =
            Notification.Action.Builder(Icon.createWithResource(context, icon), context.getString(name), does(action.name)).build()
        val buttons = listOfNotNull(
            if (player.canPrevious) button(R.drawable.ic_skip_back_fill, R.string.previous, MediaAction.PREVIOUS) else null,
            if (player.playing) button(R.drawable.ic_pause_fill, R.string.pause, MediaAction.PAUSE) else button(R.drawable.ic_play_fill, R.string.play, MediaAction.PLAY),
            if (player.canNext) button(R.drawable.ic_skip_forward_fill, R.string.next, MediaAction.NEXT) else null,
        )
        val notification = builder(context, CHANNEL_MEDIA, R.drawable.ic_laptop)
            .setContentTitle(player.title.ifEmpty { player.app })
            .setContentText(player.artist.ifEmpty { player.app })
            .setSubText(shown.name)
            .setLargeIcon(shown.cover)
            .setContentIntent(screen(context, Intent(context, MainActivity::class.java)))
            .setDeleteIntent(does(MediaReceiver.WIPE))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setAutoCancel(false)
            .setShowWhen(false)
            .setLocalOnly(true)
            .setOngoing(player.playing)
            .setStyle(Notification.MediaStyle().setMediaSession(token).setShowActionsInCompactView(*buttons.indices.toList().toIntArray()))
            .setActions(*buttons.toTypedArray())
            .build()
        manager(context).notify(MEDIA, notification)
    }

    fun mediaOver(context: Context) = manager(context).cancel(MEDIA)

    fun battery(context: Context, computer: Computer, low: Boolean) {
        val percent = NumberFormat.getPercentInstance().format((computer.battery?.toInt() ?: 0) / 100.0)
        val notification = builder(context, CHANNEL_BATTERY, R.drawable.ic_battery_high)
            .setContentTitle(context.getString(R.string.battery_title, computer.name, percent))
            .setContentText(context.getString(if (low) R.string.battery_low else R.string.battery_unplug))
            .setContentIntent(screen(context, Intent(context, MainActivity::class.java)))
            .build()
        manager(context).notify(computer.id, BATTERY, notification)
    }

    // ---- Ringing ----

    fun ring(context: Context, computer: String) {
        val stop = PendingIntent.getBroadcast(
            context, 0, Intent(STOP_RINGING, null, context, StopRingingReceiver::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val show = screen(context, Intent(context, RingActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        val found = Notification.Action.Builder(
            Icon.createWithResource(context, R.drawable.ic_check), context.getString(R.string.found), stop,
        ).build()
        val notification = builder(context, CHANNEL_RING, R.drawable.ic_bell_ringing_fill)
            .setContentTitle(context.getString(R.string.ringing, computer))
            .setContentIntent(show)
            .setFullScreenIntent(show, true)
            .setDeleteIntent(stop)
            .setCategory(Notification.CATEGORY_ALARM)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .addAction(found)
            .build()
        manager(context).notify(RING, notification)
    }

    fun ringingOver(context: Context) = manager(context).cancel(RING)
}

class StopRingingReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = context.app.hub.stopRinging(tell = true)
}
