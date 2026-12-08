package dev.miniphant.app

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Owns the hub connections. They belong to the process rather than to a
 * screen: [HubService] keeps the process alive while the app is in the
 * background, and whichever entry point starts it finds the hubs connecting.
 */
class MiniphantApp : Application() {
    lateinit var hubs: HubRepository
        private set
    lateinit var notifier: Notifier
        private set

    override fun onCreate() {
        super.onCreate()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        notifier = Notifier(this)
        hubs = HubRepository(MachineStore(this), scope)
        scope.launch { hubs.machines.collect(notifier::sessionsChanged) }
        scope.launch {
            hubs.notices.collect { sent ->
                notifier.notice(hubs.machines.value.find { it.id == sent.machineId }, sent.notice)
            }
        }
        // A hub that could not be reached is retried with growing pauses; a
        // network that just appeared is the reason to stop waiting.
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) = hubs.reconnect()
            },
        )
    }
}
