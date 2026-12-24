package io.github.airtwine

import android.Manifest.permission.ANSWER_PHONE_CALLS
import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager.NameNotFoundException
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.media.AudioManager
import android.media.AudioPlaybackConfiguration
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.service.notification.StatusBarNotification
import android.telecom.TelecomManager
import android.util.Log
import uniffi.airtwine_ffi.Call

/** Between ringing and talking there may be a short nothing. */
private const val PAUSE = 1500L
private val BUSY = setOf(AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION)

/** What Android puts into the notification of a call since version 12. */
private const val ANSWER = "android.answerIntent"
private const val DECLINE = "android.declineIntent"

private val OF_PHONE = listOf("android.permission.CONTROL_INCALL_EXPERIENCE", "android.permission.MODIFY_PHONE_STATE")

/**
 * Whether the phone rings or somebody talks on it, in any app.
 *
 * The sound of the phone tells, so this works without a permission. Who calls stands in the notification.
 */
class Calls(private val context: Context, private val onChange: (Call) -> Unit) {
    private val handler = Handler(Looper.getMainLooper())
    private val audio = context.getSystemService(AudioManager::class.java)
    /** Calls that ring silently show only as notifications. */
    private val shown = LinkedHashMap<String, Caller>()
    private var last = OFF
    private val over = Runnable { change(OFF) }

    private class Caller(val who: String, val app: String, val answer: PendingIntent?, val decline: PendingIntent?, val ofPhone: Boolean)

    init {
        handler.post {
            if (Build.VERSION.SDK_INT >= 31) {
                audio.addOnModeChangedListener(context.mainExecutor) { look() }
            } else {
                // The mode changes together with what is heard.
                audio.registerAudioPlaybackCallback(
                    object : AudioManager.AudioPlaybackCallback() {
                        override fun onPlaybackConfigChanged(configs: MutableList<AudioPlaybackConfiguration>?) {
                            look()
                            handler.postDelayed(::look, PAUSE)
                        }
                    },
                    handler,
                )
            }
            look()
        }
    }

    /** Any thread may call this. */
    fun posted(sbn: StatusBarNotification) {
        val caller = caller(sbn)
        handler.post {
            shown[sbn.key] = caller
            look()
        }
    }

    /** Any thread may call this. */
    fun removed(key: String) {
        handler.post { if (shown.remove(key) != null) look() }
    }

    private fun caller(sbn: StatusBarNotification): Caller {
        val extras = sbn.notification.extras
        val packages = context.packageManager
        val app = try {
            packages.getApplicationInfo(sbn.packageName, 0).loadLabel(packages).toString()
        } catch (_: NameNotFoundException) {
            ""
        }
        // Only what belongs to the phone itself gets these. Other apps may come with the phone too.
        val ofPhone = OF_PHONE.any { packages.checkPermission(it, sbn.packageName) == PERMISSION_GRANTED }
        val who = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        return Caller(who, app, intent(sbn, ANSWER), intent(sbn, DECLINE), ofPhone)
    }

    @Suppress("DEPRECATION")
    private fun intent(sbn: StatusBarNotification, name: String) = sbn.notification.extras.get(name) as? PendingIntent

    /** The one that rings now, if any. */
    private fun ringing(): Caller? {
        val newest = shown.values.lastOrNull()
        return shown.values.lastOrNull { it.answer != null } ?: newest.takeIf { audio.mode == AudioManager.MODE_RINGTONE }
    }

    private fun canAnswer(caller: Caller) = caller.answer != null && caller.decline != null || caller.ofPhone && mayAnswer(context)

    private fun look() {
        handler.removeCallbacks(over)
        val caller = ringing()
        when {
            caller != null -> change(Call(on = true, ringing = true, who = caller.who.take(200), app = caller.app, canAnswer = canAnswer(caller)))
            // Known only by its sound so far.
            audio.mode == AudioManager.MODE_RINGTONE -> change(Call(on = true, ringing = true, who = "", app = "", canAnswer = mayAnswer(context)))
            audio.mode in BUSY || shown.isNotEmpty() -> change(ON)
            last.on -> handler.postDelayed(over, PAUSE)
        }
    }

    private fun change(call: Call) {
        if (call == last) return
        last = call
        onChange(call)
    }

    /** Takes the call that rings, or refuses it. The sound stays here. */
    fun answer(accept: Boolean) = handler.post {
        val caller = ringing()
        val how = if (accept) caller?.answer else caller?.decline
        try {
            when {
                // More reliable for real calls, because an app may not open its screen from behind.
                mayAnswer(context) && (caller == null || caller.ofPhone) -> phone(accept)
                how != null -> how.send()
                else -> Log.i(TAG, "nothing to answer")
            }
        } catch (err: PendingIntent.CanceledException) {
            Log.i(TAG, "the call is over: $err")
        } catch (err: SecurityException) {
            Log.w(TAG, "not allowed to answer", err)
        }
    }

    @Suppress("DEPRECATION")
    @SuppressLint("MissingPermission")
    private fun phone(accept: Boolean) {
        val telecom = context.getSystemService(TelecomManager::class.java)
        if (accept) telecom.acceptRingingCall() else telecom.endCall()
    }

    companion object {
        val OFF = Call(on = false, ringing = false, who = "", app = "", canAnswer = false)
        private val ON = Call(on = true, ringing = false, who = "", app = "", canAnswer = false)

        fun mayAnswer(context: Context) = context.checkSelfPermission(ANSWER_PHONE_CALLS) == PERMISSION_GRANTED
    }
}
