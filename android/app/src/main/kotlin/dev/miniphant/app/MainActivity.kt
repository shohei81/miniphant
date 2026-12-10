package dev.miniphant.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.ui.App
import dev.miniphant.app.ui.MiniphantTheme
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
        if (savedInstanceState == null) requested = Destination.of(intent)

        val app = application as MiniphantApp
        lifecycleScope.launch {
            // A foreground service may only be started while the app is
            // visible, which is also when the first machine gets paired.
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                // Someone is looking: do not make them wait out a backoff.
                app.hubs.reconnect()
                app.hubs.machines.map { it.isNotEmpty() }.distinctUntilChanged().collect { paired ->
                    if (paired) HubService.start(this@MainActivity)
                }
            }
        }
        setContent {
            MiniphantTheme {
                App(app.hubs, app.calls, app.notifier, requested, onRequestShown = { requested = null })
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requested = Destination.of(intent)
    }
}
