package dev.miniphant.app

import android.app.ForegroundServiceStartNotAllowedException
import android.app.NotificationManager
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Keeps the process, and with it the hub connections in [MiniphantApp],
 * alive while the app is in the background, so a session that starts waiting
 * for the user can still raise a notification. Runs for as long as a machine
 * is [MachineState.active].
 */
class HubService : Service() {
    private val scope = MainScope()

    /** How often the user switched the app's notifications off or on in Android's settings. */
    private val switched = MutableStateFlow(0)
    private var receives = false
    private val switches = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = switched.update { it + 1 }
    }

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
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            receives = true
            ContextCompat.registerReceiver(
                this,
                switches,
                IntentFilter(NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED),
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
        }
        scope.launch {
            val manager = NotificationManagerCompat.from(this@HubService)
            var shown: Triple<Standing, LanguageChoice, Int>? = null
            combine(app.hubs.machines, app.appearance.language.flow, switched, ::Triple).collect { (machines, language, switched) ->
                // Android drops it while notifications are off, and does not bring it back.
                val now = Triple(machines.standing, language, switched)
                if (machines.none { it.active }) {
                    stopSelf()
                } else if (now != shown && manager.areNotificationsEnabled()) {
                    manager.notify(NOTIFICATION_ID, app.notifier.connection(machines.standing))
                    shown = now
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int = START_STICKY

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        scope.cancel()
        if (receives) unregisterReceiver(switches)
        super.onDestroy()
    }

    companion object {
        // Notifier posts its own notifications under id 1 with a tag; an
        // untagged id keeps the two apart.
        private const val NOTIFICATION_ID = 2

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
