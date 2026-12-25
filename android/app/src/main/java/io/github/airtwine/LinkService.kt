package io.github.airtwine

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

/** Keeps the app and with it the link alive while the screen is off. */
class LinkService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notice = Notices.link(this, LinkNotice.of(app.hub.state.value))
        try {
            startForeground(Notices.LINK, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (err: IllegalStateException) {
            // Android may refuse this when it restarts the service on its own.
            Log.w(TAG, "not allowed to stay in the background", err)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!app.hub.hasDevices) {
            stopSelf()
            return START_NOT_STICKY
        }
        app.hub.start()
        NoticeListener.wake(this)
        return START_STICKY
    }

    companion object {
        /** Because the person wants it, or the phone has just started. */
        fun start(context: Context) {
            context.app.hub.wanted()
            launch(context)
        }

        fun launch(context: Context) {
            try {
                context.startForegroundService(Intent(context, LinkService::class.java))
            } catch (err: IllegalStateException) {
                // Only from the background, and then the next time the app is opened starts it.
                if (Build.VERSION.SDK_INT < 31 || err !is ForegroundServiceStartNotAllowedException) throw err
                Log.w(TAG, "not allowed to start in the background", err)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LinkService::class.java))
        }
    }
}

/** Back after a restart of the phone or an update of the app. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val expected = intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (expected && context.app.hub.hasDevices) LinkService.start(context)
    }
}
