package io.github.airtwine

import android.content.Context
import android.graphics.Color
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.airtwine.ui.AirtwineTheme
import io.github.airtwine.ui.MainScreen
import io.github.airtwine.ui.RingScreen
import io.github.airtwine.ui.isDark

class MainActivity : ComponentActivity() {
    override fun attachBaseContext(base: Context) = super.attachBaseContext(Language.wrap(base))

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val hub = app.hub
        setContent {
            val state by hub.state.collectAsStateWithLifecycle()
            val dark = isDark(state.settings.look)
            LaunchedEffect(dark) { showBars(dark) }
            AirtwineTheme(state.settings.look) {
                val ringing = state.ringing
                if (ringing != null) {
                    RingScreen(state.nameOf(ringing)) { hub.stopRinging(tell = true) }
                } else {
                    MainScreen(hub, state)
                }
            }
        }
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val louder = event.keyCode == KeyEvent.KEYCODE_VOLUME_UP
        val take = app.hub.volumeKeys
        if (take == null || !louder && event.keyCode != KeyEvent.KEYCODE_VOLUME_DOWN) return super.dispatchKeyEvent(event)
        if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) take(louder)
        return true
    }

    override fun onStart() {
        super.onStart()
        app.hub.visible = true
        if (app.hub.hasDevices) LinkService.start(this) else app.hub.start()
    }

    override fun onStop() {
        app.hub.visible = false
        val state = app.hub.state.value
        state.ringing?.let { Notices.ring(this, state.nameOf(it)) }
        super.onStop()
    }
}

/** On top of the lock screen while the computer looks for the phone. */
class RingActivity : ComponentActivity() {
    override fun attachBaseContext(base: Context) = super.attachBaseContext(Language.wrap(base))

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val hub = app.hub
        setContent {
            val state by hub.state.collectAsStateWithLifecycle()
            val dark = isDark(state.settings.look)
            LaunchedEffect(dark) { showBars(dark) }
            LaunchedEffect(state.ringing == null) { if (state.ringing == null) finish() }
            AirtwineTheme(state.settings.look) {
                RingScreen(state.ringing?.let(state::nameOf).orEmpty()) { hub.stopRinging(tell = true) }
            }
        }
    }
}

/** The theme of the app can differ from that of the phone, and the clock must stay readable. */
private fun ComponentActivity.showBars(dark: Boolean) {
    val style = if (dark) SystemBarStyle.dark(Color.TRANSPARENT) else SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
    enableEdgeToEdge(style, style)
}

