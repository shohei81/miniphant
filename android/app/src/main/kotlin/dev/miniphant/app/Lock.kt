package dev.miniphant.app

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Keeps the app to whoever can unlock the phone, for users who want that.
 * Leaving the app locks it, unless the app itself sent the user elsewhere for
 * a moment, such as to the camera ([Outing]).
 */
class Lock(private val context: Context, private val habits: Habits) {
    private val shut = MutableStateFlow(habits.locks.value)
    private val outing = Outing(SystemClock::elapsedRealtime)
    private var asking: CancellationSignal? = null

    val locked: StateFlow<Boolean> = shut.asStateFlow()

    /** The phone has a fingerprint, a face, a PIN or alike to ask for. */
    val possible: Boolean get() = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

    /** Nothing of the app is to be seen until the user is back in it. */
    val hides: Boolean get() = shut.value || (habits.locks.value && outing.away)

    /** The app opens another app that comes back to it with something. */
    fun stepOut() = outing.stepOut()

    /** What the app asked another one for arrived, if only that there is nothing. */
    fun answered() = outing.answered()

    /** The app is not on screen any more. */
    fun left() {
        // A question left standing over other apps could be answered there.
        asking?.cancel()
        asking = null
        if (outing.left() && habits.locks.value) shut.value = true
    }

    /** The app is in front again. */
    fun back() {
        if (outing.back() && habits.locks.value) shut.value = true
    }

    fun opened() {
        outing.forget()
        shut.value = false
    }

    /** Asks who is holding the phone, with what unlocks it; [done] hears of a yes. Before Android 11 the answer comes to [Activity.onActivityResult]. */
    fun ask(activity: Activity, title: String, done: () -> Unit) {
        if (!possible) {
            // Without a screen lock there is nothing to ask for, and nothing to protect.
            done()
            return
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            waiting = done
            @Suppress("DEPRECATION")
            val intent = context.getSystemService(KeyguardManager::class.java).createConfirmDeviceCredentialIntent(title, null) ?: return
            stepOut()
            @Suppress("DEPRECATION")
            activity.startActivityForResult(intent, REQUEST)
            return
        }
        asking?.cancel()
        val signal = CancellationSignal()
        asking = signal
        BiometricPrompt.Builder(activity)
            .setTitle(title)
            .setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
            .build()
            .authenticate(
                signal,
                activity.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = done()
                },
            )
    }

    private var waiting: (() -> Unit)? = null

    /** What came of [ask] before Android 11. */
    fun answered(request: Int, result: Int) {
        if (request != REQUEST) return
        if (result == Activity.RESULT_OK) waiting?.invoke()
        waiting = null
    }

    private companion object {
        const val REQUEST = 71
    }
}

/** The app opens another app that comes back to it with something; that does not lock it. */
fun Context.stepOut() = (applicationContext as MiniphantApp).lock.stepOut()
