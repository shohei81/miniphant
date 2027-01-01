package dev.miniphant.app

import android.app.ForegroundServiceStartNotAllowedException
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/**
 * Keeps the process, and with it the hub connections in [MiniphantApp],
 * alive while the app is in the background, so a session that starts waiting
 * for the user can still raise a notification. Runs for as long as a machine
 * is [MachineState.active].
 */
class HubService : Service() {
    private val scope = MainScope()

    override fun onCreate() {
        super.onCreate()
        val app = application as MiniphantApp
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                app.notifier.connection(app.hubs.machines.value.standing),
                // Foreground services have had types since Android 10.
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) 0 else ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
            )
        } catch (e: IllegalStateException) {
            // The system recreated the service after killing the process and
            // no longer lets a background app go to the foreground. The next
            // time the app is opened it starts the service again.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && e is ForegroundServiceStartNotAllowedException) {
                stopSelf()
                return
            }
            throw e
        }
        running.value = true
        scope.launch {
            val manager = NotificationManagerCompat.from(this@HubService)
            var shown: Shown? = null
            val notifier = app.notifier
            combine(app.hubs.machines, app.appearance.language.flow, notifier.switched, notifier.swiped) { machines, language, switched, swiped ->
                machines to Shown(machines.standing, language, switched, swiped)
            }.collect { (machines, now) ->
                if (machines.none { it.active }) {
                    stopSelf()
                } else if (now.swiped) {
                    shown = null
                } else if (now != shown && manager.areNotificationsEnabled()) {
                    manager.notify(NOTIFICATION_ID, notifier.connection(machines.standing))
                    shown = now
                }
            }
        }
    }

    /** What the notification depends on. Android drops it while it is [switched] off, and does not bring it back. */
    private data class Shown(val standing: Standing, val language: LanguageChoice, val switched: Int, val swiped: Boolean)

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == SWIPED) {
            val app = application as MiniphantApp
            app.notifier.swiped.value = true
            app.habits.connectionSwiped.value = true
        }
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        scope.cancel()
        running.value = false
        super.onDestroy()
    }

    companion object {
        // Notifier posts its own notifications under id 1 with a tag; an
        // untagged id keeps the two apart.
        private const val NOTIFICATION_ID = 2
        private const val SWIPED = "swiped"

        private val running = MutableStateFlow(false)

        /** Whether it holds the connections now. */
        val runs: StateFlow<Boolean> = running.asStateFlow()

        /** Tells the service that its notification was swiped away. */
        fun swiped(context: Context): PendingIntent =
            PendingIntent.getService(context, 0, Intent(context, HubService::class.java).setAction(SWIPED), PendingIntent.FLAG_IMMUTABLE)

        /** Must be called while the app is in the foreground. */
        fun start(context: Context) {
            ContextCompat.startForegroundService(context, Intent(context, HubService::class.java))
        }

        /**
         * Starts the service from the background where Android allows it,
         * e.g. for an app exempt from battery optimisation; does nothing
         * where it does not.
         */
        fun startIfAllowed(context: Context) {
            try {
                start(context)
            } catch (e: IllegalStateException) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S || e !is ForegroundServiceStartNotAllowedException) throw e
            }
        }
    }
}
