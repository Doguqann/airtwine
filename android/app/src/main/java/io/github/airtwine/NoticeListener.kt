package io.github.airtwine

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Drawable
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import android.util.LruCache
import androidx.core.app.NotificationCompat.MessagingStyle
import androidx.core.app.NotificationManagerCompat
import androidx.core.graphics.createBitmap
import uniffi.airtwine_ffi.Notice
import uniffi.airtwine_ffi.NoticeLine
import java.io.ByteArrayOutputStream

private const val PICTURE = 72
private const val MOST = 40
private const val LONGEST = 4000
private const val MOST_LINES = 25
private val COUNT = Regex(""" \(\d+ [^()]+\)$""")

/** What the other apps on the phone show. Android starts it once the person has allowed that. */
class NoticeListener : NotificationListenerService() {
    private val apps = LruCache<String, Pair<String, ByteArray>>(60)

    override fun onListenerConnected() {
        if (app.hub.closedByPerson) {
            Log.i(TAG, "closed by the person, so nothing runs until the app is opened")
            Notices.linkOver(this)
            requestUnbind()
            return
        }
        running = this
        if (app.hub.hasDevices) {
            app.hub.start()
            LinkService.launch(this)
        }
        app.hub.noticesChanged()
        app.hub.musicChanged()
        for (sbn in active()) callShown(sbn, true)
    }

    override fun onListenerDisconnected() {
        running = null
        app.hub.musicChanged()
        app.hub.noticesChanged()
    }

    override fun onDestroy() {
        if (running === this) running = null
        super.onDestroy()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification, ranking: RankingMap) {
        if (running !== this) return
        callShown(sbn, true)
        if (app.hub.wantsNotices && belongs(sbn)) app.hub.noticePosted(read(sbn, ranking))
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification, ranking: RankingMap, reason: Int) {
        if (running !== this) return
        callShown(sbn, false)
        if (app.hub.wantsNotices) app.hub.noticeGone(sbn.key, sbn.postTime)
    }

    /** Calls are not shown like the others, because they can be answered. */
    private fun callShown(sbn: StatusBarNotification, there: Boolean) {
        val it = sbn.notification
        if (it.category == Notification.CATEGORY_CALL && (!there || it.flags and Notification.FLAG_ONGOING_EVENT != 0)) {
            if (there) app.hub.calls.posted(sbn) else app.hub.calls.removed(sbn.key)
        }
    }

    /** The newest ones, oldest first. */
    fun all(): List<Notice> {
        val ranking = currentRanking
        return active().filter(::belongs).sortedBy { it.postTime }.takeLast(MOST).map { read(it, ranking) }
    }

    fun dismiss(key: String, time: Long) {
        // Something newer has not been seen on the computer yet.
        if (active(key).any { it.postTime <= time } || app.hub.isKnown(key, time)) cancelNotification(key)
    }

    /** Hands the text to the app as if it had been typed into the notification. */
    fun reply(key: String, text: String): Boolean {
        val action = active(key).firstOrNull()?.notification?.let(::replyAction) ?: return false
        val inputs = action.remoteInputs
        val typed = Bundle()
        for (input in inputs) if (input.allowFreeFormInput) typed.putCharSequence(input.resultKey, text)
        val filled = Intent()
        RemoteInput.addResultsToIntent(inputs, filled, typed)
        RemoteInput.setResultsSource(filled, RemoteInput.SOURCE_FREE_FORM_INPUT)
        return try {
            action.actionIntent.send(this, 0, filled)
            true
        } catch (err: PendingIntent.CanceledException) {
            Log.w(TAG, "the app does not take replies any more", err)
            false
        }
    }

    private fun active(vararg keys: String): List<StatusBarNotification> = try {
        (if (keys.isEmpty()) activeNotifications else getActiveNotifications(keys)).orEmpty().filterNotNull()
    } catch (err: SecurityException) {
        // The permission is gone, and Android just has not said so yet.
        Log.w(TAG, "notifications cannot be read", err)
        emptyList()
    }

    private fun belongs(sbn: StatusBarNotification): Boolean {
        val it = sbn.notification
        // Not FLAG_LOCAL_ONLY: Samsung Health and others set it because they have an app for the watch.
        val skipped = Notification.FLAG_GROUP_SUMMARY or Notification.FLAG_ONGOING_EVENT or Notification.FLAG_FOREGROUND_SERVICE
        return sbn.packageName != packageName && it.flags and skipped == 0 &&
            it.category !in setOf(Notification.CATEGORY_TRANSPORT, Notification.CATEGORY_PROGRESS, Notification.CATEGORY_SERVICE) &&
            (title(it).isNotEmpty() || text(it).isNotEmpty())
    }

    private fun read(sbn: StatusBarNotification, ranking: RankingMap): Notice {
        val it = sbn.notification
        val chat = MessagingStyle.extractMessagingStyleFromNotification(it)
        val rank = Ranking().takeIf { rank -> ranking.getRanking(sbn.key, rank) }
        // What the person chose for this kind. The phone lowers single ones, for example while it is in use.
        val importance = rank?.channel?.importance ?: rank?.importance
        val quiet = rank != null && importance != null &&
            (importance < NotificationManagerCompat.IMPORTANCE_DEFAULT || !rank.matchesInterruptionFilter())
        val (name, icon) = appOf(sbn)
        val title = title(it).ifEmpty { name }
        // Android 15 and later hide some texts, and the writers with them. That is not the owner's own chat.
        val hidden = chat?.messages.orEmpty().all { line -> line.person?.name.isNullOrEmpty() }
        val lines = chat?.messages.orEmpty().takeLast(MOST_LINES)
        // Assistants write under the name that the app gave to the owner. A real answer of the owner has no writer.
        val answered = !it.extras.getCharSequenceArray(Notification.EXTRA_REMOTE_INPUT_HISTORY).isNullOrEmpty()
        val alone = !answered && lines.isNotEmpty() && lines.all { line -> chat?.writer(line).isNullOrEmpty() }
        val face = it.getLargeIcon() ?: chat?.messages?.lastOrNull()?.person?.icon?.toIcon(this)
        return Notice(
            key = sbn.key,
            app = sbn.packageName,
            appName = name,
            title = title,
            text = text(it),
            time = sbn.postTime.toULong(),
            canReply = replyAction(it) != null,
            quiet = quiet,
            picture = face?.let(::picture) ?: icon,
            lines = lines.map { line ->
                val writer = if (hidden || alone && line.person != null) title else chat?.writer(line).orEmpty()
                NoticeLine(writer, line.text.clean(), line.timestamp.toULong())
            },
        )
    }

    /** Empty for the owner of the phone. */
    private fun MessagingStyle.writer(line: MessagingStyle.Message): String {
        val person = line.person ?: return ""
        val mine = if (person.key != null) person.key == user.key else person.name == user.name
        return if (mine) "" else person.name.clean()
    }

    private fun title(it: Notification): String {
        val chat = it.extras.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE).clean()
        // WhatsApp writes "Family (3 messages)", and that changes with every message.
        return chat.replace(COUNT, "").ifEmpty { it.extras.getCharSequence(Notification.EXTRA_TITLE).clean() }
    }

    private fun text(it: Notification): String {
        val lines = it.extras.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)
        if (!lines.isNullOrEmpty()) return lines.joinToString("\n").clean()
        return (it.extras.getCharSequence(Notification.EXTRA_BIG_TEXT) ?: it.extras.getCharSequence(Notification.EXTRA_TEXT)).clean()
    }

    private fun CharSequence?.clean() = this?.toString()?.trim()?.take(LONGEST).orEmpty()

    private fun replyAction(it: Notification): Notification.Action? =
        it.actions.orEmpty().firstOrNull { action -> action.actionIntent != null && action.remoteInputs.orEmpty().any { input -> input.allowFreeFormInput } }

    private fun appOf(sbn: StatusBarNotification): Pair<String, ByteArray> {
        apps[sbn.packageName]?.let { return it }
        val info = try {
            packageManager.getApplicationInfo(sbn.packageName, 0)
        } catch (_: PackageManager.NameNotFoundException) {
            // Hidden from this app, but the notification brings its own copy.
            @Suppress("DEPRECATION")
            sbn.notification.extras.getParcelable<ApplicationInfo>("android.appInfo")?.takeIf { it.packageName == sbn.packageName }
        }
        val name = info?.loadLabel(packageManager)?.toString() ?: sbn.packageName
        val icon = info?.loadIcon(packageManager)?.let(::draw) ?: ByteArray(0)
        return (name to icon).also { apps.put(sbn.packageName, it) }
    }

    private fun picture(icon: Icon): ByteArray? = try {
        icon.loadDrawable(this)?.let(::draw)
    } catch (err: RuntimeException) {
        Log.w(TAG, "unreadable picture", err)
        null
    }

    private fun draw(drawable: Drawable): ByteArray {
        val bitmap = createBitmap(PICTURE, PICTURE)
        drawable.setBounds(0, 0, PICTURE, PICTURE)
        drawable.draw(Canvas(bitmap))
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        bitmap.recycle()
        return out.toByteArray()
    }

    companion object {
        /** There is one at most, and only while Android lets it run. */
        @Volatile
        var running: NoticeListener? = null
            private set

        /** After [requestUnbind] Android waits for this. */
        fun wake(context: Context) {
            if (running == null && allowed(context)) requestRebind(ComponentName(context, NoticeListener::class.java))
        }

        fun allowed(context: Context) =
            context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)

        fun askForAccess(context: Context) {
            val me = ComponentName(context, NoticeListener::class.java)
            val list = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
            val mine = Intent("android.settings.NOTIFICATION_LISTENER_DETAIL_SETTINGS")
                .putExtra("android.provider.extra.NOTIFICATION_LISTENER_COMPONENT_NAME", me.flattenToString())
            val exact = Build.VERSION.SDK_INT >= 30 && mine.resolveActivity(context.packageManager) != null
            Notices.open(context, if (exact) mine else list)
        }
    }
}
