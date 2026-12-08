package dev.miniphant.app

import android.app.Application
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
    }
}
