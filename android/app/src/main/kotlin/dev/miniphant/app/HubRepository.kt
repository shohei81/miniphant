package dev.miniphant.app

import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Hub
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.HubObserver
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Routine
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.pairingLinkAddress

/** A session on one of the paired machines. */
data class SessionKey(val machineId: String, val sessionId: String)

/** A paired machine as the UI sees it. Deliberately without the pairing link. */
data class MachineState(
    val id: String,
    val address: String,
    /** Name the user gave the machine on this phone. */
    val localName: String?,
    /** Name the hub last reported for itself. */
    val hubName: String?,
    val status: Status,
    /**
     * What the hub last sent. Kept through reconnects, so a flaky network
     * does not empty the list, and dropped once the pairing stops working.
     */
    val snapshot: Machine?,
    /** The machine's bots, kept and dropped like [snapshot]. Null until the hub has listed them. */
    val bots: List<Bot>?,
) {
    val name: String get() = localName ?: hubName ?: address
    val sessions: List<Session> get() = snapshot?.sessions.orEmpty()

    /** The hub said this phone may watch and read but not type or manage bots. */
    val readOnly: Boolean get() = snapshot?.control == false

    /** Prompts, keys and bot management can be sent right now. */
    val controllable: Boolean get() = status is Status.Connected && snapshot?.control == true
}

/** Something a bot on [machineId] wants the user to see. */
class MachineNotice(val machineId: String, val notice: Notice)

/** Keeps one live [Hub] per paired machine and publishes what they report. */
class HubRepository(
    private val store: MachineStore,
    private val scope: CoroutineScope,
) {
    private class Connection(val link: String, val hub: Hub, val observer: Observer)

    /** Guards [connections] and every write to [state]. */
    private val lock = Any()
    private val connections = HashMap<String, Connection>()
    private val state = MutableStateFlow(emptyList<MachineState>())

    // The hub sends a notice once, so a few are buffered rather than lost
    // while the collector is busy with an earlier one.
    private val incoming = MutableSharedFlow<MachineNotice>(extraBufferCapacity = 16)

    /** One thread, so saves reach the disk in the order they were made. */
    private val writer = Dispatchers.IO.limitedParallelism(1)

    val machines: StateFlow<List<MachineState>> = state.asStateFlow()
    val notices: SharedFlow<MachineNotice> = incoming.asSharedFlow()

    init {
        synchronized(lock) {
            for (saved in store.load()) {
                state.value += MachineState(
                    id = saved.id,
                    address = pairingLinkAddress(saved.link),
                    localName = saved.localName,
                    hubName = saved.hubName,
                    status = Status.Connecting,
                    snapshot = null,
                    bots = null,
                )
                connect(saved.id, saved.link)
            }
        }
    }

    /**
     * Saves a pairing link and connects with it. The link takes the place of
     * [replaces]'s, or of the machine already paired at its address;
     * otherwise it adds a machine.
     */
    @Throws(HubException::class)
    fun pair(link: String, localName: String?, replaces: String?) {
        val address = pairingLinkAddress(link)
        synchronized(lock) {
            val existing = state.value.find { it.id == replaces }
                ?: state.value.find { it.address == address }
            val machine = MachineState(
                id = existing?.id ?: UUID.randomUUID().toString(),
                address = address,
                localName = localName ?: existing?.localName,
                hubName = existing?.hubName,
                status = Status.Connecting,
                snapshot = null,
                bots = null,
            )
            connections.remove(machine.id)?.close()
            state.value =
                if (existing == null) {
                    state.value + machine
                } else {
                    state.value.map { if (it.id == machine.id) machine else it }
                }
            connect(machine.id, link)
            persist()
        }
    }

    fun rename(id: String, localName: String?) {
        synchronized(lock) {
            update(id) { it.copy(localName = localName) }
            persist()
        }
    }

    fun remove(id: String) {
        synchronized(lock) {
            connections.remove(id)?.close()
            state.value = state.value.filterNot { it.id == id }
            persist()
        }
    }

    /**
     * Retries every failed connection now instead of after its backoff. For
     * the moments a retry is likely to work: the network came back, or the
     * user is looking.
     */
    fun reconnect() {
        synchronized(lock) {
            for (connection in connections.values) connection.hub.reconnect()
        }
    }

    @Throws(HubException::class)
    suspend fun read(session: SessionKey, lines: UInt): String =
        hub(session.machineId).read(session.sessionId, lines)

    @Throws(HubException::class)
    suspend fun prompt(session: SessionKey, text: String) =
        hub(session.machineId).prompt(session.sessionId, text)

    @Throws(HubException::class)
    suspend fun keys(session: SessionKey, keys: List<String>) =
        hub(session.machineId).keys(session.sessionId, keys)

    @Throws(HubException::class)
    suspend fun createBot(
        machineId: String,
        name: String,
        title: String,
        harness: String,
        cwd: String?,
        instructions: String,
    ) = hub(machineId).createBot(name, title, harness, cwd, instructions)

    @Throws(HubException::class)
    suspend fun startBot(machineId: String, bot: String) = hub(machineId).startBot(bot)

    @Throws(HubException::class)
    suspend fun removeBot(machineId: String, bot: String) = hub(machineId).removeBot(bot)

    @Throws(HubException::class)
    suspend fun setRoutine(machineId: String, bot: String, routine: Routine) =
        hub(machineId).setRoutine(bot, routine)

    @Throws(HubException::class)
    suspend fun removeRoutine(machineId: String, bot: String, routine: String) =
        hub(machineId).removeRoutine(bot, routine)

    private fun hub(machineId: String): Hub =
        synchronized(lock) { connections[machineId]?.hub }
            ?: throw HubException.Closed("this machine is no longer paired")

    private fun connect(id: String, link: String) {
        val observer = Observer(id)
        connections[id] = Connection(link, Hub.connect(link, observer), observer)
    }

    private fun Connection.close() {
        observer.active = false
        hub.destroy()
    }

    private fun update(id: String, change: (MachineState) -> MachineState) {
        state.value = state.value.map { if (it.id == id) change(it) else it }
    }

    private fun persist() {
        val saved = state.value.map {
            SavedMachine(it.id, connections.getValue(it.id).link, it.localName, it.hubName)
        }
        scope.launch(writer) { store.save(saved) }
    }

    /** Called on the client core's own threads. */
    private inner class Observer(private val id: String) : HubObserver {
        /**
         * Cleared when the hub is replaced or removed, whose late callbacks
         * must not overwrite its successor's state. Guarded by [lock].
         */
        var active = true

        override fun statusChanged(status: Status) {
            synchronized(lock) {
                if (!active) return
                // The core stops trying in these two states, so what it
                // last reported will not be refreshed.
                val over = status is Status.Rejected || status is Status.Untrusted
                update(id) {
                    it.copy(
                        status = status,
                        snapshot = it.snapshot.takeUnless { over },
                        bots = it.bots.takeUnless { over },
                    )
                }
            }
        }

        override fun machineChanged(machine: Machine) {
            synchronized(lock) {
                if (!active) return
                val renamed = state.value.first { it.id == id }.hubName != machine.name
                update(id) { it.copy(hubName = machine.name, snapshot = machine) }
                if (renamed) persist()
            }
        }

        override fun botsChanged(bots: List<Bot>) {
            synchronized(lock) {
                if (active) update(id) { it.copy(bots = bots) }
            }
        }

        override fun notice(notice: Notice) {
            incoming.tryEmit(MachineNotice(id, notice))
        }
    }
}
