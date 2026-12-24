package io.github.airtwine

import android.app.Application
import android.content.Context
import android.content.res.Configuration

const val TAG = "Airtwine"

class App : Application() {
    val hub by lazy { Hub(this) }
    val ringer by lazy { Ringer(this) }

    override fun onCreate() {
        super.onCreate()
        Language.apply(this)
        Notices.createChannels(this)
    }

    /** Android has set its own language again. */
    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        Language.apply(this)
        // Their names are in the settings of the phone.
        Notices.createChannels(this)
    }
}

val Context.app get() = applicationContext as App
