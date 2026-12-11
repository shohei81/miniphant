package dev.miniphant.app

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import dev.miniphant.app.call.Calls
import dev.miniphant.app.call.isWith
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
    /** For work that outlives every screen, as long as the process does. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    lateinit var hubs: HubRepository
        private set
    lateinit var notifier: Notifier
        private set
    lateinit var calls: Calls
        private set
    lateinit var appearance: Appearance
        private set
    lateinit var archives: Archives
        private set
    lateinit var signIns: SignIns
        private set

    override fun onCreate() {
        super.onCreate()
        appearance = Appearance(this)
        hubs = HubRepository(MachineStore(this), scope)
        notifier = Notifier(this, hubs, scope)
        calls = Calls(this, hubs)
        archives = Archives(this, hubs, scope)
        signIns = SignIns(this, hubs, scope)
        scope.launch { hubs.machines.collect(notifier::machinesChanged) }
        scope.launch {
            hubs.events.collect { event ->
                when (event) {
                    is HubEvent.Noticed -> notifier.notice(event.machineId, event.notice)
                    is HubEvent.ChatSeen -> notifier.chatSeen(event.bot, event.seq)
                    is HubEvent.NoticesSeen -> notifier.noticesSeen(event.machineId, event.notices)
                    // On a call the answer is heard; a notification would only sound over it.
                    is HubEvent.Answered -> if (!calls.current.value.isWith(event.bot)) {
                        notifier.answered(event.bot, event.seq, hubs.chats.value[event.bot].orEmpty())
                    }
                }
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
