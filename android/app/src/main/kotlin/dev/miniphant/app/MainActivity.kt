package dev.miniphant.app

import android.content.Context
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
    /** The session a notification asked to open, until the UI has shown it. */
    private var requested by mutableStateOf<SessionKey?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // A recreated activity restores its own screen; the intent was
        // handled the first time.
        if (savedInstanceState == null) requested = intent.sessionKey()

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
                App(app.hubs, app.notifier, requested, onRequestShown = { requested = null })
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requested = intent.sessionKey()
    }

    private fun Intent.sessionKey(): SessionKey? {
        val machine = getStringExtra(EXTRA_MACHINE) ?: return null
        val session = getStringExtra(EXTRA_SESSION) ?: return null
        return SessionKey(machine, session)
    }

    companion object {
        private const val EXTRA_MACHINE = "machine"
        private const val EXTRA_SESSION = "session"

        /** Opens the app on one session's screen. */
        fun sessionIntent(context: Context, session: SessionKey): Intent =
            Intent(context, MainActivity::class.java)
                .putExtra(EXTRA_MACHINE, session.machineId)
                .putExtra(EXTRA_SESSION, session.sessionId)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
