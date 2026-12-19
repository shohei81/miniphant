package dev.miniphant.app

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.LocaleList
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
import androidx.compose.ui.platform.LocalResources
import androidx.core.graphics.drawable.toDrawable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.ui.App
import dev.miniphant.app.ui.MiniphantTheme
import dev.miniphant.app.ui.Theme
import dev.miniphant.app.ui.isDark
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    /** Where a notification asked to go, until the UI has gone there. */
    private var requested by mutableStateOf<Destination?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // A recreated activity restores its own screen; the intent was
        // handled the first time.
        if (savedInstanceState == null) {
            requested = Destination.of(intent)
            (application as MiniphantApp).notifier.opened(intent)
        }

        val app = application as MiniphantApp
        lifecycleScope.launch {
            // A foreground service may only be started while the app is
            // visible, which is also when the first machine gets paired.
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                // Someone is looking: do not make them wait out a backoff.
                app.hubs.reconnect()
                app.hubs.machines.map { it.isNotEmpty() }.distinctUntilChanged().collect { paired ->
                    if (paired) {
                        HubService.start(this@MainActivity)
                        CatchUpJob.schedule(this@MainActivity)
                    } else {
                        CatchUpJob.cancel(this@MainActivity)
                    }
                }
            }
        }
        setContent {
            val theme by app.appearance.theme.collectAsStateWithLifecycle()
            val language by app.appearance.language.collectAsStateWithLifecycle()
            val dark = theme.isDark()
            val base = LocalContext.current
            val tag = language.tag
            val localized = remember(tag, base) {
                if (tag == null) {
                    base
                } else {
                    val config = Configuration(base.resources.configuration).apply {
                        setLocales(LocaleList.forLanguageTags(tag))
                    }
                    base.createConfigurationContext(config)
                }
            }
            CompositionLocalProvider(
                LocalContext provides localized,
                LocalConfiguration provides localized.resources.configuration,
                LocalResources provides localized.resources,
            ) {
                MiniphantTheme(dark) {
                    val background = Theme.colors.background
                    LaunchedEffect(dark, background) { dress(dark, background.toArgb()) }
                    App(
                        app.hubs,
                        app.calls,
                        app.archives,
                        app.signIns,
                        app.notifier,
                        app.appearance,
                        requested,
                        onRequestShown = { requested = null },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requested = Destination.of(intent)
        (application as MiniphantApp).notifier.opened(intent)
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
