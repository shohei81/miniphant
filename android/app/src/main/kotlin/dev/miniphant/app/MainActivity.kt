package dev.miniphant.app

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.LocaleList
import android.view.WindowManager
import android.view.View
import android.view.ContextThemeWrapper
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.Density
import androidx.core.graphics.drawable.toDrawable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.ui.App
import dev.miniphant.app.ui.LocalLocked
import dev.miniphant.app.ui.LockScreen
import dev.miniphant.app.ui.MiniphantTheme
import dev.miniphant.app.ui.Request
import dev.miniphant.app.ui.Theme
import dev.miniphant.app.ui.isDark
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    /** What a notification or a link asked for, until the UI has gone there. */
    private var requested by mutableStateOf<Request?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // A recreated activity restores its own screen; the intent was
        // handled the first time.
        if (savedInstanceState == null) {
            requested = requestIn(intent)
            (application as MiniphantApp).notifier.opened(intent)
        }

        val app = application as MiniphantApp
        // At once when the lock is switched on: the list of recent apps gets its picture before the app is stopped.
        lifecycleScope.launch { app.habits.locks.flow.collect(::hideInRecents) }
        lifecycleScope.launch {
            // A foreground service may only be started while the app is
            // visible, which is also when the first machine gets paired or
            // is taken back in.
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                // Someone is looking: do not make them wait out a backoff.
                app.hubs.reconnect()
                app.hubs.machines.map { machines -> machines.any { it.active } }.distinctUntilChanged().collect { active ->
                    if (active) {
                        HubService.start(this@MainActivity)
                        CatchUpJob.schedule(this@MainActivity)
                    } else {
                        CatchUpJob.cancel(this@MainActivity)
                    }
                }
            }
        }
        setContent {
            val theme by app.appearance.theme.flow.collectAsStateWithLifecycle()
            val language by app.appearance.language.flow.collectAsStateWithLifecycle()
            val lightGround by app.appearance.light.flow.collectAsStateWithLifecycle()
            val darkGround by app.appearance.dark.flow.collectAsStateWithLifecycle()
            val family by app.appearance.colors.flow.collectAsStateWithLifecycle()
            val points by app.appearance.textSize.flow.collectAsStateWithLifecycle()
            val locked by app.lock.locked.collectAsStateWithLifecycle()
            val dark = theme.isDark()
            val base = LocalContext.current
            val configuration = LocalConfiguration.current
            val tag = language.tag
            val localized = remember(tag, base, configuration) {
                if (tag == null) {
                    base
                } else {
                    val config = Configuration(configuration).apply {
                        setLocales(LocaleList.forLanguageTags(tag))
                    }
                    // A wrapper, so that the activity behind it is still found by what starts other activities.
                    ContextThemeWrapper(base, R.style.Theme_Miniphant).apply { applyOverrideConfiguration(config) }
                }
            }
            val colors = remember(family, dark, lightGround, darkGround) {
                themes.find { it.name == family }?.colors(dark) ?: (if (dark) darkGround else lightGround).colors
            }
            val density = LocalDensity.current
            CompositionLocalProvider(
                LocalDensity provides Density(density.density, density.fontScale * points / USUAL_TEXT),
                LocalContext provides localized,
                LocalConfiguration provides localized.resources.configuration,
                LocalResources provides localized.resources,
            ) {
                MiniphantTheme(colors) {
                    val background = Theme.colors.background
                    val shownDark = Theme.colors.dark
                    LaunchedEffect(shownDark, background) { dress(shownDark, background.toArgb()) }
                    CompositionLocalProvider(LocalLocked provides locked) {
                        App(app, requested, onRequestShown = { requested = null })
                    }
                    if (locked) LockScreen(app.lock)
                    LaunchedEffect(locked) { veil(locked) }
                }
            }
        }
    }

    /** Keeps what the app shows out of the list of recent apps, or lets it in again. */
    private fun hideInRecents(hidden: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(!hidden)
        } else if (hidden) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    override fun onStop() {
        super.onStop()
        if (isChangingConfigurations) return
        // From here on Android may end the app at any time.
        (application as MiniphantApp).drafts.keep()
        val lock = (application as MiniphantApp).lock
        lock.left()
        // At once, as nothing is drawn any more until the user is back.
        veil(lock.hides)
    }

    override fun onResume() {
        super.onResume()
        // Answers of other apps have arrived by now.
        val lock = (application as MiniphantApp).lock
        lock.back()
        veil(lock.hides)
    }

    /** Hides what the window shows, for the moment until the lock's own window is over it. */
    private fun veil(hidden: Boolean) {
        findViewById<View>(android.R.id.content).visibility = if (hidden) View.INVISIBLE else View.VISIBLE
    }

    @Deprecated("Seen here before what asked for it is composed again; and the way to unlock before Android 11")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        val lock = (application as MiniphantApp).lock
        lock.answered()
        lock.answered(requestCode, resultCode)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requested = requestIn(intent)
        (application as MiniphantApp).notifier.opened(intent)
    }

    /** A code read by the phone's own camera app arrives as its link. */
    private fun requestIn(intent: Intent): Request? {
        if (intent.action == Intent.ACTION_VIEW) return intent.dataString?.let(Request::Link)
        return requestedSession(intent)?.let(Request::Session)
    }

    /**
     * Makes the window and the system's bars part of the theme: the bars
     * show the background through, without a scrim, and their icons are
     * dark on a light theme and light on a dark one.
     */
    private fun dress(dark: Boolean, background: Int) {
        val bars =
            if (dark) {
                SystemBarStyle.dark(Color.TRANSPARENT)
            } else {
                SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
            }
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) window.isNavigationBarContrastEnforced = false
        // What shows while a screen is laid out, and behind the keyboard as it slides.
        window.setBackgroundDrawable(background.toDrawable())
    }
}
