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
import dev.miniphant.app.call.CallPhase
import dev.miniphant.app.call.CallState
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Keeps the process, and with it the hub connections and a voice call in
 * [MiniphantApp], alive while the app is in the background, so a session
 * that starts waiting for the user can still raise a notification and a
 * call goes on with the screen off. Runs for as long as a machine is paired.
 */
class HubService : Service() {
    private val scope = MainScope()

    /** Whether the service is in the foreground for a call, which takes the microphone. */
    private var onCall = false

    override fun onCreate() {
        super.onCreate()
        val app = application as MiniphantApp
        // Only the call's bot and phase show in the notification; what was
        // heard changes with every word and must not post it again.
        val calls = app.calls.current
            .map { call -> call?.takeIf { it.phase != CallPhase.Ended }?.copy(heard = "", reply = "", problem = null, trouble = null) }
            .distinctUntilChanged()
        try {
            show(app.hubs.machines.value, app.calls.current.value, starting = true)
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
        scope.launch {
            combine(app.hubs.machines, calls, ::Pair).collect { (machines, call) ->
                if (machines.isEmpty()) stopSelf() else show(machines, call, starting = false)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_END_CALL) (application as MiniphantApp).calls.end()
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    /**
     * Shows the call while there is one and the connections otherwise. The
     * service is put in the foreground again whenever a call starts or
     * ends, because that changes what it is in the foreground for.
     */
    private fun show(machines: List<MachineState>, call: CallState?, starting: Boolean) {
        val app = application as MiniphantApp
        val live = call?.takeIf { it.phase != CallPhase.Ended }
        val notification =
            if (live != null) {
                val end = PendingIntent.getService(
                    this,
                    0,
                    Intent(this, HubService::class.java).setAction(ACTION_END_CALL),
                    PendingIntent.FLAG_IMMUTABLE,
                )
                app.notifier.call(live, end)
            } else {
                app.notifier.connection(machines)
            }
        if (starting || onCall != (live != null)) {
            onCall = live != null
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, types(onCall))
        } else if (NotificationManagerCompat.from(this).areNotificationsEnabled()) {
            NotificationManagerCompat.from(this).notify(NOTIFICATION_ID, notification)
        }
    }

    /** Foreground services have had types since Android 10, and one for the microphone since Android 11. */
    private fun types(onCall: Boolean): Int =
        when {
            Build.VERSION.SDK_INT < Build.VERSION_CODES.Q -> 0

            onCall && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R ->
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE

            else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
        }

    companion object {
        // Notifier posts its own notifications under id 1 with a tag; an
        // untagged id keeps the two apart.
        private const val NOTIFICATION_ID = 2
        private const val ACTION_END_CALL = "dev.miniphant.app.END_CALL"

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
