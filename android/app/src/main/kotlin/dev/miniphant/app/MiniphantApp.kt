package dev.miniphant.app

import android.app.Application
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.speak

/**
 * Owns the hub connections. They belong to the process rather than to a
 * screen: [HubService] keeps the process alive while the app is in the
 * background, and whichever entry point starts it finds the hubs connecting.
 */
class MiniphantApp : Application() {
    /** For work that outlives every screen, as long as the process does. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    lateinit var phone: ThisPhone
        private set
    lateinit var hubs: HubRepository
        private set
    lateinit var notifier: Notifier
        private set
    lateinit var appearance: Appearance
        private set
    /** The app in its own language, for what it says without a screen. */
    lateinit var speaking: Speaking
        private set
    lateinit var habits: Habits
        private set
    lateinit var sent: SentFiles
        private set
    lateinit var drafts: Drafts
        private set
    lateinit var questions: Questions
        private set
    lateinit var sshKeys: SshKeys
        private set
    lateinit var lock: Lock
        private set
    lateinit var newVersions: NewVersions
        private set
    lateinit var outages: Outages
        private set
    lateinit var networks: Networks
        private set
    lateinit var shells: Shells
        private set
    lateinit var sshShells: SshShells
        private set
    lateinit var pageStores: PageStores
        private set
    val log = ConnectionLog()

    /** What the core was told to speak. */
    private var japanese = false

    override fun onCreate() {
        super.onCreate()
        appearance = Appearance(this)
        speaking = Speaking(this, appearance.language)
        sayLanguage()
        habits = Habits(this)
        lock = Lock(this, habits)
        sshKeys = SshKeys(this)
        phone = ThisPhone(this, habits.mark)
        hubs = HubRepository(MachineStore(this), SealedDevices(this), phone, sshKeys, scope, log) { it.describeStatus(speaking.resources) }
        networks = Networks(this)
        scope.launch { networks.place.collect(hubs::placeChanged) }
        shells = Shells(hubs, habits)
        sshShells = SshShells(sshKeys)
        sent = SentFiles(cacheDir, hubs::download)
        drafts = Drafts(speaking, hubs, sent, scope)
        questions = Questions(hubs::question, hubs::answer, scope)
        notifier = Notifier(speaking, hubs, habits, scope)
        newVersions = newVersions(this)
        outages = Outages(getSharedPreferences("outages", MODE_PRIVATE), lastEnd())
        pageStores = PageStores(this)
        scope.launch(Dispatchers.Main) {
            hubs.machines.map { machines -> machines.mapTo(HashSet()) { it.id } }.distinctUntilChanged().collect(pageStores::keepOnly)
        }
        scope.launch {
            hubs.machines.collect { machines ->
                notifier.machinesChanged(machines)
                questions.machinesChanged(machines)
                newVersions.machinesChanged(machines)
                outages.machinesChanged(machines)
            }
        }
        scope.launch {
            appearance.language.flow.drop(1).collect {
                languageChanged()
                notifier.languageChanged()
            }
        }
        scope.launch { questions.asked.collect(notifier::questionsChanged) }
        scope.launch { hubs.asks.collect(notifier::asksChanged) }
        scope.launch { hubs.yours.state.collect { notifier.joiningChanged(it.joining) } }
        scope.launch {
            hubs.events.collect { event ->
                when (event) {
                    is HubEvent.Noticed -> notifier.notice(event.machineId, event.notice)
                    is HubEvent.NoticesSeen -> notifier.noticesSeen(event.machineId, event.notices)
                    is HubEvent.LetGo -> drafts.letGo(event.machineId)
                }
            }
        }
        // A hub that could not be reached is retried with growing pauses; a
        // network that just appeared is the reason to stop waiting.
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    phone.device.networkChanged()
                    hubs.reconnect()
                }

                override fun onLost(network: Network) = phone.device.networkChanged()

                override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) = phone.device.networkChanged()
            },
        )
    }

    override fun onConfigurationChanged(now: Configuration) {
        super.onConfigurationChanged(now)
        languageChanged()
    }

    private fun languageChanged() {
        val before = japanese
        sayLanguage()
        if (japanese != before) hubs.languageChanged()
    }

    /** For what comes from the core: the sentences on what a hub refuses, and the demo. */
    private fun sayLanguage() {
        japanese = speaking.resources.language.language == "ja"
        speak(japanese)
    }
}
