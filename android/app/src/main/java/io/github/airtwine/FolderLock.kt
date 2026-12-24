package io.github.airtwine

import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.SystemClock
import android.util.Log
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

private const val STAYS_OPEN_MS = 5 * 60_000L

/** Whoever finds this phone unlocked should not get to the files of the computer, too. */
object FolderLock {
    private var openUntil = 0L

    fun exists(context: Context) = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

    fun isShut(context: Context) = exists(context) && SystemClock.elapsedRealtime() >= openUntil

    /** From now on it counts how long nobody looked. */
    fun left() {
        openUntil = SystemClock.elapsedRealtime() + STAYS_OPEN_MS
    }

    /** Finger, face, or what unlocks the phone. */
    suspend fun open(context: Context, title: String): Boolean {
        val yes = suspendCancellableCoroutine { answer ->
            val builder = BiometricPrompt.Builder(context).setTitle(title)
            if (Build.VERSION.SDK_INT >= 30) {
                builder.setAllowedAuthenticators(Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL)
            } else {
                @Suppress("DEPRECATION")
                builder.setDeviceCredentialAllowed(true)
            }
            val stop = CancellationSignal()
            answer.invokeOnCancellation { stop.cancel() }
            builder.build().authenticate(stop, context.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    if (answer.isActive) answer.resume(true)
                }

                override fun onAuthenticationError(code: Int, why: CharSequence) {
                    Log.i(TAG, "not unlocked: $code")
                    if (answer.isActive) answer.resume(false)
                }
            })
        }
        if (yes) left()
        return yes
    }
}
