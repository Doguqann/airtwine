package io.github.airtwine

import android.app.AlarmManager
import android.app.NotificationManager
import android.app.NotificationManager.INTERRUPTION_FILTER_ALL
import android.app.NotificationManager.INTERRUPTION_FILTER_PRIORITY
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log

private const val SLACK_MS = 15_000L

/** Do Not Disturb for a while. Who may still call is what the person chose in the settings of the phone. */
class Focus(private val context: Context, private val store: Store, private val onChange: (Long) -> Unit) {
    private val notifications = context.getSystemService(NotificationManager::class.java)
    private val alarms = context.getSystemService(AlarmManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val over = AlarmManager.OnAlarmListener { set(0) }

    /** After a new start of the app, which may have come long after the end. */
    fun resume(): Boolean = main.post {
        val until = store.focusUntil
        if (until > System.currentTimeMillis()) schedule(until) else if (until > 0) set(0)
    }

    /** Milliseconds since 1970, or 0 to end it. */
    fun set(until: Long): Boolean = main.post {
        val before = store.focusUntil
        alarms.cancel(over)
        store.focusUntil = until
        if (until > 0) {
            if (before == 0L) quiet(true)
            schedule(until)
        } else {
            if (before > 0L) quiet(false)
            onChange(0)
        }
    }

    private fun schedule(until: Long) {
        alarms.setWindow(AlarmManager.RTC_WAKEUP, until, SLACK_MS, "focus", over, main)
        onChange(until)
    }

    private fun quiet(on: Boolean) {
        if (!allowed(context)) return
        try {
            if (on) {
                // Whoever has it on already keeps it afterwards.
                store.focusMine = notifications.currentInterruptionFilter == INTERRUPTION_FILTER_ALL
                if (store.focusMine) notifications.setInterruptionFilter(INTERRUPTION_FILTER_PRIORITY)
            } else if (store.focusMine) {
                store.focusMine = false
                notifications.setInterruptionFilter(INTERRUPTION_FILTER_ALL)
            }
        } catch (err: SecurityException) {
            Log.w(TAG, "do not disturb stays as it is", err)
        }
    }

    companion object {
        fun allowed(context: Context) = context.getSystemService(NotificationManager::class.java).isNotificationPolicyAccessGranted

        fun askForAccess(context: Context) {
            val own = Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS, Uri.parse("package:${context.packageName}"))
            for (intent in listOf(own, Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))) try {
                return context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (_: ActivityNotFoundException) {
                continue
            }
        }
    }
}
