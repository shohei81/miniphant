package dev.miniphant.app

import android.content.Context
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import uniffi.mphant_ffi.CircleDevice
import uniffi.mphant_ffi.CircleInterface
import uniffi.mphant_ffi.CircleMachine
import uniffi.mphant_ffi.CircleSink
import uniffi.mphant_ffi.Enrolled
import uniffi.mphant_ffi.Hub
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Joining
import uniffi.mphant_ffi.Sharing

/** What came about without the user, or waits for their word. A machine is known by the id of its [hub][about]. */
sealed interface News {
    /** The machine it is about, if it is about one. */
    val about: String?

    /** Another of the user's devices shares the machine, and this phone has it now. */
    data class Added(override val about: String, val machine: String, val by: String?) : News

    /** This phone is none of the user's devices any more. */
    data class Removed(val by: String?) : News {
        override val about get() = null
    }

    /** The machine alone lets this phone in no more. [told] is set once the user put its card away: the machine's page goes on saying it. */
    data class ShutOut(override val about: String, val machine: String, val by: String?, val told: Boolean = false) : News

    /** The user added the machine here and was not asked yet whether their other devices get it. */
    data class Unasked(override val about: String) : News
}

/** What the phone keeps of the user's devices. */
interface DevicesStore {
    /** What the client core knows of them. It holds a key. */
    var circle: String?

    /** What the user has not seen or answered yet: the app may end before they look. */
    var news: List<News>
}

/** The user's devices and machines as this phone knows them. */
data class DevicesState(
    /** This phone first; empty until it joined others. */
    val devices: List<CircleDevice> = emptyList(),
    /** The machines all of them have. */
    val machines: List<CircleMachine> = emptyList(),
    /** Those of this phone that the others could get, by their hub. */
    val sharing: Map<String, Sharing> = emptyMap(),
    val news: List<News> = emptyList(),
    /** Whether to join the devices of another, the first to ask first. */
    val joining: List<Joining> = emptyList(),
) {
    val others: List<CircleDevice> get() = devices.filter { !it.`this` }

    /** Every device of the user has the machine. */
    fun isShared(hub: String?): Boolean = others.isNotEmpty() && machines.any { it.machineId == hub }

    fun shutOut(hub: String?): News.ShutOut? = news.firstNotNullOfOrNull { one -> (one as? News.ShutOut)?.takeIf { it.about == hub } }

    /** The machine to ask about whether the others get it. */
    val unasked: Pair<String, Sharing>?
        get() = news.firstNotNullOfOrNull { one -> (one as? News.Unasked)?.let { sharing[it.about]?.let { to -> it.about to to } } }

    /** What the user is to be told, a card each; what one device added is on one. */
    val untold: List<List<News>>
        get() = news.filter { it !is News.Unasked && (it as? News.ShutOut)?.told != true }
            .groupBy { if (it is News.Added) News.Added::class to it.by else it }.values.toList()
}

/** Keeps the user's devices in step through the client core, which [open] makes, and what the user is to hear of it. */
class UserDevices(
    private val store: DevicesStore,
    private val machines: Machines,
    private val scope: CoroutineScope,
    open: (saved: String?, sink: CircleSink) -> CircleInterface,
) {
    /** The machines this phone has a login for, by the ids of their hubs. */
    interface Machines {
        val hubs: Set<String>

        fun nameOf(hub: String): String?

        /** Connects with the machine, in place of the login there was for it. */
        fun keep(machine: Enrolled)

        fun drop(hubs: List<String>)
    }

    /** What is to be done, one after another: the core calls from threads of its own, some of it before [circle] is there. */
    private val calls = Channel<() -> Unit>(Channel.UNLIMITED)
    private val known = MutableStateFlow(DevicesState(news = store.news))
    private val circle = open(store.circle, Sink())

    val state: StateFlow<DevicesState> = known.asStateFlow()

    init {
        scope.launch {
            refresh()
            for (call in calls) call()
        }
    }

    private fun later(call: () -> Unit) {
        calls.trySend(call)
    }

    private fun refresh() {
        val shared = circle.machines()
        known.update { state ->
            state.copy(
                devices = circle.devices(),
                machines = shared,
                sharing = machines.hubs.mapNotNull { hub -> circle.sharing(hub)?.let { hub to it } }.toMap(),
            )
        }
        val hubs = shared.map { it.machineId }
        val joined = known.value.others.isNotEmpty()
        news { news -> news.filterNot { it is News.Unasked && it.about in hubs || it is News.Removed && joined } }
    }

    private fun news(change: (List<News>) -> List<News>) {
        val before = known.value.news
        val now = change(before)
        if (now == before) return
        store.news = now
        known.update { it.copy(news = now) }
    }

    /** For each machine the phone connects to. */
    fun attach(hub: Hub) = circle.attach(hub)

    /** The user added the machine on this phone. */
    fun added(hub: String) = later { news { it.without(hub) + News.Unasked(hub) } }

    /** The machine lets this phone in. */
    fun letIn(hub: String) = later { news { news -> news.filterNot { it is News.ShutOut && it.about == hub } } }

    /** The user took the machine off this phone alone: it does not come back by itself. */
    fun forget(hub: String) = later {
        circle.forgetMachine(hub)
        dropped(listOf(hub))
    }

    fun told(news: List<News>) = later {
        news { all ->
            all.mapNotNull {
                when {
                    it !in news -> it
                    it is News.ShutOut && it.about in machines.hubs -> it.copy(told = true)
                    else -> null
                }
            }
        }
    }

    /** Gives the machine to the user's other devices. */
    @Throws(HubException::class)
    suspend fun share(hub: String) {
        scope.async { circle.share(hub) }.await()
        leaveOpen(hub)
    }

    fun keepHere(hub: String) {
        later { circle.keepHere(hub) }
        leaveOpen(hub)
    }

    /** The user is not asked again whether to share the machine: its page has a button for it. */
    fun leaveOpen(hub: String) = later { news { it - News.Unasked(hub) } }

    fun join(joining: Joining) = later {
        circle.join(joining.number)
        answered { it == joining }
    }

    fun decline(joining: Joining) = later {
        circle.decline(joining.number)
        answered { it == joining }
    }

    private fun answered(which: (Joining) -> Boolean) = known.update { it.copy(joining = it.joining.filterNot(which)) }

    /** The devices that go with [device] unless the user keeps them, the newest first. */
    fun goesWith(device: CircleDevice): List<CircleDevice> = circle.goesWith(device.id)

    /** Removes [device] from every machine, with those that go with it but for [keep]. */
    @Throws(HubException::class)
    suspend fun remove(device: CircleDevice, keep: List<String>, itsMachine: Boolean) =
        scope.async { circle.removeDevice(device.id, keep, itsMachine) }.await()

    /** Takes the machine from all of the user's devices, this one too. */
    fun removeMachine(hub: String) = later { circle.removeMachine(hub) }

    /** Ends once the machines that answer have heard it. Goes on when nobody waits for it any more. */
    suspend fun leave() = scope.async { circle.leave() }.await()

    private fun dropped(hubs: List<String>) {
        news { it.without(*hubs.toTypedArray()) }
        answered { it.machineId in hubs }
    }

    private fun List<News>.without(vararg hubs: String) = filterNot { it.about in hubs }

    private inner class Sink : CircleSink {
        // At once: the core tells the others only what is on disk.
        override fun save(state: String) {
            store.circle = state
        }

        override fun changed() = later(::refresh)

        override fun came(machine: Enrolled, by: String?) = later {
            val hub = machine.machineId
            val new = hub !in machines.hubs
            machines.keep(machine)
            news { news ->
                news.without(hub) + listOfNotNull(News.Added(hub, machines.nameOf(hub) ?: machine.machine, by).takeIf { new })
            }
        }

        override fun gone(machineIds: List<String>) = later {
            machines.drop(machineIds)
            dropped(machineIds)
        }

        override fun removed(by: String?) = later {
            news { news -> news.filterNot { it is News.Removed || it is News.Unasked } + News.Removed(by) }
        }

        override fun shutOut(machineId: String, by: String?) = later {
            val name = machines.nameOf(machineId) ?: circle.machines().find { it.machineId == machineId }?.name ?: return@later
            news { it.without(machineId) + News.ShutOut(machineId, name, by) }
        }

        override fun asksToJoin(join: Joining) = later { known.update { it.copy(joining = it.joining + join) } }
    }
}

/** The [DevicesStore] of the app: what lets its reader pass for this phone is sealed as the logins are. */
class SealedDevices(context: Context) : DevicesStore {
    private val circleFile = SealedFile(context, "circle")
    private val newsFile = SealedFile(context, "news")

    override var circle: String?
        get() = circleFile.read()
        set(value) = circleFile.write(value.orEmpty())

    override var news: List<News>
        get() {
            val saved = JSONArray(newsFile.read() ?: return emptyList())
            return List(saved.length(), saved::getJSONObject).mapNotNull(::decode)
        }
        set(value) = newsFile.write(JSONArray(value.map(::encode)).toString())

    private fun encode(news: News): JSONObject {
        val json = JSONObject().putOpt(HUB, news.about)
        return when (news) {
            is News.Added -> json.put(KIND, "added").put(MACHINE, news.machine).putOpt(BY, news.by)
            is News.Removed -> json.put(KIND, "removed").putOpt(BY, news.by)
            is News.ShutOut -> json.put(KIND, "shut-out").put(MACHINE, news.machine).putOpt(BY, news.by).put(TOLD, news.told)
            is News.Unasked -> json.put(KIND, "unasked")
        }
    }

    private fun decode(json: JSONObject): News? = when (json.getString(KIND)) {
        "added" -> News.Added(json.getString(HUB), json.getString(MACHINE), json.stringOrNull(BY))
        "removed" -> News.Removed(json.stringOrNull(BY))
        "shut-out" -> News.ShutOut(json.getString(HUB), json.getString(MACHINE), json.stringOrNull(BY), json.getBoolean(TOLD))
        "unasked" -> News.Unasked(json.getString(HUB))
        // From a newer version.
        else -> null
    }

    private companion object {
        const val KIND = "kind"
        const val HUB = "hub"
        const val MACHINE = "machine"
        const val BY = "by"
        const val TOLD = "told"
    }
}
