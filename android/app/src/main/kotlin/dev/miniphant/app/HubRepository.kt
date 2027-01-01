package dev.miniphant.app

import java.time.ZoneId
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mphant_ffi.AgentCommand
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.AskAnswer
import uniffi.mphant_ffi.CameAlong
import uniffi.mphant_ffi.Changes
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.Circle
import uniffi.mphant_ffi.ConnectionCheck
import uniffi.mphant_ffi.Conversation
import uniffi.mphant_ffi.DeviceAdded
import uniffi.mphant_ffi.DeviceInfo
import uniffi.mphant_ffi.Diagnosis
import uniffi.mphant_ffi.DoorWay
import uniffi.mphant_ffi.EnrollException
import uniffi.mphant_ffi.Enrolled
import uniffi.mphant_ffi.FileText
import uniffi.mphant_ffi.Folder
import uniffi.mphant_ffi.Folders
import uniffi.mphant_ffi.FoundConversations
import uniffi.mphant_ffi.FoundFiles
import uniffi.mphant_ffi.FoundFolders
import uniffi.mphant_ffi.FoundText
import uniffi.mphant_ffi.Hub
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.HubObserver
import uniffi.mphant_ffi.Introduced
import uniffi.mphant_ffi.LinkException
import uniffi.mphant_ffi.LiveScreen
import uniffi.mphant_ffi.LiveScreenListener
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.MachineUsage
import uniffi.mphant_ffi.NewSession
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.OwnDevice
import uniffi.mphant_ffi.Page
import uniffi.mphant_ffi.PageDoor
import uniffi.mphant_ffi.PromptListener
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.Route
import uniffi.mphant_ffi.ScreenSize
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionChatListener
import uniffi.mphant_ffi.SetUpStep
import uniffi.mphant_ffi.SshException
import uniffi.mphant_ffi.SshJoined
import uniffi.mphant_ffi.StartOptions
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.StepDetail
import uniffi.mphant_ffi.Subagent
import uniffi.mphant_ffi.TerminalColors
import uniffi.mphant_ffi.Viewport
import uniffi.mphant_ffi.WantsIn
import uniffi.mphant_ffi.demoLogin
import uniffi.mphant_ffi.demoName
import uniffi.mphant_ffi.freeMachineName
import uniffi.mphant_ffi.invitationMachineId
import uniffi.mphant_ffi.linkAddresses
import uniffi.mphant_ffi.loginIsDemo
import uniffi.mphant_ffi.loginMachineId
import uniffi.mphant_ffi.reachesFromAnywhere
import uniffi.mphant_ffi.sameHub
import uniffi.mphant_ffi.sshCheck

/** A session on one of the paired machines. */
data class SessionKey(val machineId: String, val sessionId: String)

/** A paired machine as the UI sees it. Deliberately without its login. */
data class MachineState(
    val id: String,
    /** Name the user gave the machine on this phone. */
    val localName: String?,
    /** Name the hub last reported for itself, with a number behind it where another machine has it. */
    val hubName: String?,
    val status: Status,
    /**
     * What the hub last sent. Kept through reconnects, so a flaky network
     * does not empty the list, and dropped once the pairing stops working.
     */
    val snapshot: Machine?,
    /** How the hub is reached while it is connected. */
    val route: Route? = null,
    /** Its login is from before machines found each other by themselves and leads nowhere: it has to be paired once more. */
    val pairAgain: Boolean = false,
    /** Set for a machine reached through SSH: `user@host`. */
    val ssh: String? = null,
    /** The user leaves it in; one left out is not connected to and shows nothing. */
    val on: Boolean = true,
    /** When its connection was lost, in milliseconds since the Unix epoch; null while it is there. */
    val awaySince: Long? = null,
    /** What tells it from every other machine on each of the user's devices; null for one to [pairAgain]. */
    val hub: String? = null,
    /** It lives in the app, to try it without a computer. */
    val demo: Boolean = false,
    /** Where its hub is found, as its login says. */
    val addresses: List<String> = emptyList(),
    /** Why it does not answer, while it does not. */
    val silence: Silence? = null,
    /** It was reached at its Tailscale address since the app started. */
    val proven: Boolean = false,
) {
    val name: String get() = localName ?: hubName ?: ssh?.substringAfter('@').orEmpty()
    val connected: Boolean get() = on && status is Status.Connected

    /** It has an address of Tailscale, by which it is reached from anywhere. */
    val anywhere: Boolean get() = addresses.any(::isTailscales)

    /** This phone connects to it, now or once it is back. Any other stays [Status.Connecting] until the user does something. */
    val active: Boolean get() = on && !pairAgain

    val sessions: List<Session> get() = snapshot?.sessions.orEmpty()

    /** The hub said this phone may watch and read but not type into sessions. */
    val readOnly: Boolean get() = snapshot?.control == false

    /** Sessions can be started, typed into and closed right now. */
    val controllable: Boolean get() = connected && snapshot?.control == true
}

/** Something a hub reported that is over once it has been shown. */
sealed interface HubEvent {
    /** An agent or a device on [machineId] wants the user to see [notice]. */
    class Noticed(val machineId: String, val notice: Notice) : HubEvent

    /** The notices with these ids, from [machineId], were seen on some device. */
    class NoticesSeen(val machineId: String, val notices: List<ULong>) : HubEvent

    /** The connection to [machineId] was given up for another or for none, and with it the prompts that waited there. */
    class LetGo(val machineId: String) : HubEvent
}

/** A machine that asks to be let in to [machineId]. */
data class Asks(val machineId: String, val wants: WantsIn)

/** One of the machines a newly paired one brought along, by the id of its [hub]: [id] once it was added; without it, it is still [coming] or could not be reached. [told] is set once the user saw that it was added. */
data class Came(val hub: String, val name: String, val id: String?, val coming: Boolean = false, val told: Boolean = false)

/** How many messages of a conversation are loaded and kept; the hub sends fewer when they would not fit one message. */
const val CHAT_LIMIT = 1000

/** How long the messages of a conversation that was started over have to arrive before it is shown. */
private const val ANEW_MILLIS = 150L

/** How long an agent may take to open the conversation it was started with before that counts as empty. */
private const val RESUMED_MILLIS = 10_000L

/** How many files or lines a search in a session's folder lists. */
private const val FOUND_LIMIT = 200u

/** How many earlier conversations of a machine are listed, and how many a search in them finds. */
private const val EARLIER_LIMIT = 300u
private const val EARLIER_FOUND_LIMIT = 50u

/** Keeps one live [Hub] per paired machine and publishes what they report. */
class HubRepository(
    private val store: MachineStore,
    devices: DevicesStore,
    private val phone: ThisPhone,
    private val sshKeys: SshKeys,
    private val scope: CoroutineScope,
    private val log: ConnectionLog,
    private val describe: (MachineState) -> String,
) {
    /** [hub] is null while the machine is switched off, and until what signs in over SSH is unlocked. */
    private class Connection(var login: String, val ssh: SshSignIn?, val observer: Observer?, var hub: Hub? = null)

    /** Guards [connections] and every write to [state]. */
    private val lock = Any()
    private val connections = HashMap<String, Connection>()
    private val state = MutableStateFlow(emptyList<MachineState>())

    /** Where this phone is. Guarded by [lock]. */
    private var place = Place()

    private val conversations = MutableStateFlow(emptyMap<SessionKey, List<ChatMessage>>())

    private val asking = MutableStateFlow(emptyList<Asks>())
    private val along = MutableStateFlow(emptyMap<String, List<Came>>())

    private val told = MutableStateFlow(emptyList<MachineUsage>())

    /** How many views show each session's conversation. Guarded by [lock]. */
    private val watched = HashMap<SessionKey, Int>()

    /** Who hears each followed session's conversation; a replaced one is not listened to. Guarded by [lock]. */
    private val followers = HashMap<SessionKey, SessionFollower>()

    /** Sessions started with an earlier conversation, which the machine finds only once their agent has it open. Guarded by [lock]. */
    private val resuming = HashSet<SessionKey>()

    /** Following and leaving a session take turns, so a late leave cannot undo a follow. */
    private val turns = Mutex()

    // The hub reports these once, so a few are buffered rather than lost
    // while the collector is busy with an earlier one.
    private val incoming = MutableSharedFlow<HubEvent>(extraBufferCapacity = 16)

    /** One thread, so saves reach the disk in the order they were made. */
    private val writer = Dispatchers.IO.limitedParallelism(1)

    val machines: StateFlow<List<MachineState>> = state.asStateFlow()

    /**
     * The conversation of each session a view [watchSession]es, as far as
     * [followSession] fetched it and the hub sent since, oldest first.
     */
    val sessionChats: StateFlow<Map<SessionKey, List<ChatMessage>>> = conversations.asStateFlow()
    val events: SharedFlow<HubEvent> = incoming.asSharedFlow()

    /** The machines that want to be let in somewhere now, the first to ask first. */
    val asks: StateFlow<List<Asks>> = asking.asStateFlow()

    /** What each machine paired since the app started brought along. */
    val cameAlong: StateFlow<Map<String, List<Came>>> = along.asStateFlow()

    /** What each machine last said of its agents' limits and spending, also one that is away. */
    val usage: StateFlow<List<MachineUsage>> = told.asStateFlow()

    /** The user's other devices, and the machines that come and go with them. */
    val yours: UserDevices

    init {
        synchronized(lock) {
            val kept = store.load()
            for (saved in kept) {
                val hub = machineIn(saved.login)
                state.value += MachineState(
                    id = saved.id,
                    localName = saved.localName,
                    hubName = saved.hubName,
                    status = Status.Connecting,
                    snapshot = null,
                    pairAgain = hub == null,
                    ssh = saved.ssh?.address,
                    on = saved.on,
                    awaySince = saved.awaySince,
                    hub = hub,
                    demo = loginIsDemo(saved.login),
                    addresses = linkAddresses(saved.login),
                )
            }
            // Before the first connection: a machine is told whose device this is.
            yours = UserDevices(devices, KnownMachines(), scope) { saved, sink ->
                Circle(phone.device, OwnDevice(phone.name, phone.kind), saved, state.value.mapNotNull { it.hub }, sink)
            }
            for (saved in kept) connect(saved.id, saved.login, saved.ssh, saved.on)
        }
    }

    /** What tells the machine of [login] from every other; null for a login from before that leads nowhere. */
    private fun machineIn(login: String): String? = try {
        loginMachineId(login)
    } catch (_: LinkException) {
        null
    }

    /** Has the machine that shows [link] let this phone in, and connects with it. Returns the machine's id. */
    @Throws(EnrollException::class)
    suspend fun enroll(link: String): String =
        // Not in the caller's scope: a code works once, so what it gave has to be kept even if nobody waits for it any more.
        scope.async {
            val enrolled = phone.device.enroll(link, phone.name, phone.kind)
            add(enrolled.login, enrolled.machine, localName = null, ssh = null).also { yours.added(enrolled.machineId) }
        }.await()

    /** Connects with a machine that was joined over SSH, signed in to with [ssh]. Returns its id. Joining proved which machine it is. */
    fun add(joined: SshJoined, localName: String?, ssh: SshSignIn): String =
        add(joined.login, joined.machine, localName, ssh).also { machineIn(joined.login)?.let(yours::added) }

    /** Adds the machine that lives in the app. */
    fun addDemo(): String = add(demoLogin(), demoName(), localName = null, ssh = null)

    /** Has the demo begin anew in the language the app speaks now. */
    fun languageChanged() {
        synchronized(lock) {
            val demo = state.value.find { it.demo } ?: return
            connections.getValue(demo.id).close(demo.id)
            forget(demo.id)
            update(demo.id) { it.copy(hubName = nameBeside(it.id, demoName()), status = Status.Connecting, snapshot = null) }
            connect(demo.id, demoLogin(), ssh = null, demo.on)
            persist()
        }
    }

    /** The machine this phone has a login for already, however old, known by its hub's certificate and nothing else. Guarded by [lock]. */
    private fun entryOf(login: String): MachineState? =
        state.value.find { sameHub(connections.getValue(it.id).login, login) }

    /**
     * Keeps [login] and connects with it. It takes the place of the one this
     * phone had for the same machine, however that was reached. Another
     * machine of the same name gets a number behind it.
     */
    private fun add(login: String, hubName: String, localName: String?, ssh: SshSignIn?): String {
        synchronized(lock) {
            val existing = entryOf(login)
            val machine = MachineState(
                id = existing?.id ?: UUID.randomUUID().toString(),
                localName = localName ?: existing?.localName,
                hubName = nameBeside(existing?.id, hubName),
                status = Status.Connecting,
                snapshot = null,
                ssh = ssh?.address,
                hub = machineIn(login),
                demo = loginIsDemo(login),
                addresses = linkAddresses(login),
            )
            connections.remove(machine.id)?.close(machine.id)
            forget(machine.id)
            state.value =
                if (existing == null) {
                    state.value + machine
                } else {
                    state.value.map { if (it.id == machine.id) machine else it }
                }
            connect(machine.id, login, ssh, on = true)
            persist()
            return machine.id
        }
    }

    /** What the machine [id] is called here when its hub says [hubName]: never as another one is, whenever it says so. Guarded by [lock]. */
    private fun nameBeside(id: String?, hubName: String): String =
        freeMachineName(hubName, state.value.filter { it.id != id }.map { it.name })

    /** Enrolls with the machines that [from] introduced this phone to, each by itself, so that none waits for one that is off. */
    private fun comeAlong(from: String, machines: List<Introduced>) {
        val known = synchronized(lock) { connections.values.mapNotNull { machineIn(it.login) } }
        for (one in machines) {
            val hub = try {
                invitationMachineId(one.link)
            } catch (_: LinkException) {
                continue
            }
            val new = hub !in known && along.value[from].orEmpty().none { it.hub == hub && it.coming }
            if (new) note(from, hub, Came(hub, one.machine, id = null, coming = true))
            scope.launch {
                when (val came = phone.device.enrollWithAll(listOf(one), known, phone.name, phone.kind).firstOrNull()) {
                    is CameAlong.Enrolled -> {
                        val enrolled = came.enrolled
                        val id = add(enrolled.login, enrolled.machine, localName = null, ssh = null)
                        note(from, hub, Came(hub, enrolled.machine, id))
                    }
                    is CameAlong.Missed -> note(from, hub, Came(hub, came.machine, id = null))
                    // The invitation was taken before.
                    null -> if (new) note(from, hub, null)
                }
            }
        }
    }

    /** The user has seen which machines [from] brought along so far. */
    fun told(from: String) = along.update { all ->
        val came = all[from] ?: return@update all
        all + (from to came.map { if (it.id != null) it.copy(told = true) else it })
    }

    /** What is known of the machine with this [hub] now, in place of what was. */
    private fun note(from: String, hub: String, came: Came?) = along.update { all ->
        val before = all[from].orEmpty()
        val at = before.indexOfFirst { it.hub == hub }
        val now = if (at < 0) before + listOfNotNull(came) else before.take(at) + listOfNotNull(came) + before.drop(at + 1)
        all + (from to now)
    }

    /** Answers the machine that wants in; it asks no more afterwards. */
    @Throws(HubException::class)
    suspend fun answerAsk(asks: Asks, answer: AskAnswer) = hub(asks.machineId).answerAsk(asks.wants.ask, answer)

    /** Leaves the machine out, which ends the connection to it, or takes it back in. */
    fun setOn(id: String, on: Boolean) {
        synchronized(lock) {
            val machine = state.value.find { it.id == id } ?: return
            val connection = connections[id] ?: return
            if (machine.on == on) return
            connection.close(id)
            forget(id)
            update(id) { it.copy(on = on, status = Status.Connecting, route = null, snapshot = null) }
            connect(id, connection.login, connection.ssh, on)
            persist()
        }
    }

    /** What signs in to the machine over SSH, for one reached that way. */
    fun sshOf(id: String): SshSignIn? = synchronized(lock) { connections[id]?.ssh }

    fun rename(id: String, localName: String?) {
        synchronized(lock) {
            update(id) { it.copy(localName = localName) }
            persist()
        }
    }

    /**
     * Connects to the machine once more, apart from its live connection, from
     * whatever network the phone is on now: the route and access it got, or
     * what to check. A success also retries the live connection at once.
     */
    @Throws(HubException::class)
    suspend fun checkConnection(id: String): ConnectionCheck {
        val connection = synchronized(lock) { connections[id] } ?: throw HubException.Closed(about(id))
        val check = uniffi.mphant_ffi.checkConnection(connection.login, phone.device)
        when (check) {
            is ConnectionCheck.Reached -> connection.hub?.reconnect()
            // The system's own words are for whoever is to find out why.
            is ConnectionCheck.Unreached -> state.value.find { it.id == id }?.let { log.add(it.name, check.detail, failed = true) }
        }
        return check
    }

    /** The same for a machine reached over SSH: whether this phone may type there. */
    @Throws(SshException::class)
    suspend fun checkSsh(id: String): Boolean {
        val connection = synchronized(lock) { connections[id] } ?: throw SshException.JoinAgain()
        val ssh = connection.ssh ?: throw SshException.JoinAgain()
        val auth = sshKeys.auth(ssh) ?: throw SshException.SignInRefused(emptyList())
        val control = sshCheck(connection.login, sshKeys.target(ssh), auth)
        connection.hub?.reconnect()
        return control
    }

    /** Takes the machine off this phone alone. */
    fun remove(id: String) {
        val hub = state.value.find { it.id == id }?.hub
        drop(id)
        hub?.let(yours::forget)
    }

    private fun drop(id: String) {
        synchronized(lock) {
            connections.remove(id)?.close(id)
            forget(id)
            state.value = state.value.filterNot { it.id == id }
            persist()
        }
    }

    /** The machines as [yours] deals with them. */
    private inner class KnownMachines : UserDevices.Machines {
        override val hubs: Set<String> get() = synchronized(lock) { state.value.mapNotNullTo(HashSet()) { it.hub } }

        override fun nameOf(hub: String): String? = synchronized(lock) { state.value.find { it.hub == hub }?.name }

        override fun keep(machine: Enrolled) {
            add(machine.login, machine.machine, localName = null, ssh = null)
        }

        override fun drop(hubs: List<String>) = synchronized(lock) {
            for (machine in state.value) if (machine.hub in hubs) drop(machine.id)
        }
    }

    /**
     * Retries every failed connection now instead of after its backoff. For
     * the moments a retry is likely to work: the network came back, or the
     * user is looking.
     */
    fun reconnect() {
        synchronized(lock) {
            for (connection in connections.values) connection.hub?.reconnect()
        }
    }

    @Throws(HubException::class)
    suspend fun prompt(session: SessionKey, text: String) =
        hub(session.machineId).prompt(session.sessionId, text)

    /**
     * Sends [text] as [prompt] does, now or once the machine is there again,
     * and returns the key that names it. [listener] hears of all prompts to
     * [session] from now on, until [HubEvent.LetGo].
     */
    @Throws(HubException::class)
    fun sendPrompt(session: SessionKey, text: String, listener: PromptListener): ULong =
        hub(session.machineId).sendPrompt(session.sessionId, text, listener)

    /** Takes back the prompt [key] of [machineId]; false once it went out. */
    @Throws(HubException::class)
    suspend fun cancelPrompt(machineId: String, key: ULong): Boolean = hub(machineId).cancelPrompt(key)

    /** What sessions can be started with on the machine, and the folders it proposes. While that says there is `more`, it is worth asking again. */
    @Throws(HubException::class)
    suspend fun startOptions(machineId: String): StartOptions = hub(machineId).startOptions()

    /** The folders in [path] on the machine: absolute, or `~` for the home folder. */
    @Throws(HubException::class)
    suspend fun folders(machineId: String, path: String): Folders = hub(machineId).folders(path)

    /** Folders below the home folder of the machine whose name has the last word of [query]: ask again while there may be more. */
    @Throws(HubException::class)
    suspend fun findFolders(machineId: String, query: String): FoundFolders = hub(machineId).findFolders(query, 50u)

    /** What the agents on the machine kept of earlier conversations and can go on with, the one used last first. */
    @Throws(HubException::class)
    suspend fun conversations(machineId: String): List<Conversation> = hub(machineId).conversations(EARLIER_LIMIT)

    /** Those in which the user or the agent said [query]. A new search ends the one before, which is refused then. */
    @Throws(HubException::class)
    suspend fun findConversations(machineId: String, query: String): FoundConversations =
        hub(machineId).findConversations(query, EARLIER_FOUND_LIMIT)

    /** Opens a session, of the user's shell when [new] has no harness, and returns its id. */
    @Throws(HubException::class)
    suspend fun newSession(machineId: String, new: NewSession): String {
        // One that ended is there again before the machine has answered.
        val again = new.was?.let { SessionKey(machineId, it) }
        if (again != null) synchronized(lock) { resuming += again }
        val opened = hub(machineId).newSession(new).session
        if (new.resume != null) synchronized(lock) { resuming += SessionKey(machineId, opened) }
        return opened
    }

    /** Opens a session in which [harness] is installed or the user signed in to it, and returns its id. It ends when that is done. */
    @Throws(HubException::class)
    suspend fun setUpAgent(machineId: String, harness: String, step: SetUpStep, viewport: Viewport): String =
        hub(machineId).setUpAgent(harness, step, viewport).session

    /**
     * Ends [session]: its terminal and every program in it, and with
     * [removeWorktree] the working tree the hub made for it. The hub refuses
     * that, and the session goes on, while there is work in it.
     */
    @Throws(HubException::class)
    suspend fun closeSession(session: SessionKey, removeWorktree: Boolean) =
        hub(session.machineId).closeSession(session.sessionId, removeWorktree)

    /** Names [session], or gives it back its folder's name when [name] is null. */
    @Throws(HubException::class)
    suspend fun renameSession(session: SessionKey, name: String?) =
        hub(session.machineId).renameSession(session.sessionId, name)

    /** Keeps [session] before the others of its machine, on every device, or lets it go again. */
    @Throws(HubException::class)
    suspend fun pinSession(session: SessionKey, on: Boolean) = hub(session.machineId).pinSession(session.sessionId, on)

    /**
     * Tells the machine [session] was on screen here, so that one that
     * finished stops counting as news on every device.
     */
    suspend fun seen(session: SessionKey) {
        try {
            hub(session.machineId).seen(session.sessionId)
        } catch (_: HubException) {
            // The connection is down; it is said again after the next change.
        }
    }

    /** What [session] asks now, read from its terminal; null when it waits for nothing. */
    @Throws(HubException::class)
    suspend fun question(session: SessionKey): Question? =
        hub(session.machineId).question(session.sessionId)

    /**
     * Presses [keys] in [session] if it still asks the question [seen], which
     * the hub reads again first, and then types [text], for an answer in the
     * user's own words.
     */
    @Throws(HubException::class)
    suspend fun answer(session: SessionKey, seen: String, keys: List<String>, text: String?): Answered =
        hub(session.machineId).answer(session.sessionId, seen, keys, text)

    /** Presses [keys] in [session]'s terminal. */
    @Throws(HubException::class)
    suspend fun keys(session: SessionKey, vararg keys: String) =
        hub(session.machineId).keys(session.sessionId, keys.toList())

    /** What went into the step [seq] of [session]'s conversation and what came out. */
    @Throws(HubException::class)
    suspend fun stepDetail(session: SessionKey, seq: ULong): StepDetail =
        hub(session.machineId).stepDetail(session.sessionId, seq)

    /** The subagents of [session]'s conversation, the latest first. */
    @Throws(HubException::class)
    suspend fun subagents(session: SessionKey): List<Subagent> = hub(session.machineId).subagents(session.sessionId)

    /** The commands [session]'s agent has now, its `/` menu; empty when there is none to read, which may change. */
    @Throws(HubException::class)
    suspend fun agentCommands(session: SessionKey): List<AgentCommand> =
        hub(session.machineId).agentCommands(session.sessionId)

    /** Stops what [session]'s agent does now, the way this agent wants it. */
    @Throws(HubException::class)
    suspend fun stop(session: SessionKey) = hub(session.machineId).stop(session.sessionId)

    /**
     * Shows [session]'s terminal live until the result is destroyed, at
     * [size] or, without one, at the size it has. Null once the machine is
     * no longer paired.
     */
    fun liveScreen(session: SessionKey, size: ScreenSize?, colors: TerminalColors, listener: LiveScreenListener): LiveScreen? =
        synchronized(lock) { connections[session.machineId]?.hub }?.liveScreen(session.sessionId, size, colors, listener)

    /** One folder of [session]'s working folder, [path] relative to it. */
    @Throws(HubException::class)
    suspend fun folder(session: SessionKey, path: String): Folder =
        hub(session.machineId).files(session.sessionId, path)

    /** A file of [session]'s working folder, [path] relative to it. */
    @Throws(HubException::class)
    suspend fun file(session: SessionKey, path: String): FileText =
        hub(session.machineId).readFile(session.sessionId, path)

    /** The files of [session]'s working folder whose path matches [query] loosely, the best first. */
    @Throws(HubException::class)
    suspend fun findFiles(session: SessionKey, query: String): FoundFiles =
        hub(session.machineId).findFiles(session.sessionId, query, FOUND_LIMIT)

    /** The lines in the text files of [session]'s working folder that contain [query]. */
    @Throws(HubException::class)
    suspend fun findText(session: SessionKey, query: String): FoundText =
        hub(session.machineId).findText(session.sessionId, query, FOUND_LIMIT)

    /** What changed in [session]'s folder: its working tree against HEAD, or during [turn]. */
    @Throws(HubException::class)
    suspend fun changes(session: SessionKey, turn: UInt?): Changes =
        hub(session.machineId).diff(session.sessionId, turn)

    /** A file as it is, e.g. a picture a message names; [path] is relative to [session]'s folder or absolute. */
    @Throws(HubException::class)
    suspend fun download(session: SessionKey, path: String): ByteArray =
        hub(session.machineId).download(session.sessionId, path)

    /** What programs serve as web pages on the machine, for [session] alone or all of it. The machine asks each for its title, so ask only for what is on show. */
    @Throws(HubException::class)
    suspend fun pages(machineId: String, session: String?): List<Page> = hub(machineId).pages(session)

    /** The way from this phone's web view to the machine's pages. It is open until the result is destroyed. */
    @Throws(HubException::class)
    fun pageDoor(machineId: String): PageDoor = hub(machineId).pageDoor(DoorWay.PROXY)

    /** Puts a file on the machine for an agent to read and returns where it is there. */
    @Throws(HubException::class)
    suspend fun upload(machineId: String, name: String, data: ByteArray): String = hub(machineId).upload(name, data)

    /** A view shows [session]'s conversation from now on; pair with [unwatchSession]. */
    fun watchSession(session: SessionKey) {
        synchronized(lock) { watched[session] = (watched[session] ?: 0) + 1 }
    }

    /** A view stopped showing [session]'s conversation; once none shows it, the hub stops sending it. */
    fun unwatchSession(session: SessionKey) {
        synchronized(lock) {
            val views = (watched[session] ?: return) - 1
            if (views > 0) {
                watched[session] = views
                return
            }
            watched.remove(session)
        }
        scope.launch {
            turns.withLock {
                val hub = synchronized(lock) {
                    // Watched again in the meantime, e.g. after a rotation.
                    if (session in watched) return@withLock
                    followers.remove(session)
                    conversations.value -= session
                    connections[session.machineId]?.hub
                } ?: return@withLock
                try {
                    hub.leaveSession(session.sessionId)
                } catch (_: HubException) {
                    // Gone with the connection, which ends the following as well.
                }
            }
        }
    }

    /**
     * Fetches the end of [session]'s conversation into [sessionChats] and has
     * the hub send what changes from then on, for as long as the connection
     * lasts: call it again after every reconnect. The history replaces what
     * was known, as the hub numbers messages anew with every call.
     */
    @Throws(HubException::class)
    suspend fun followSession(session: SessionKey) {
        turns.withLock {
            val follower = SessionFollower(session)
            synchronized(lock) {
                if (session !in watched) return
                followers[session] = follower
            }
            val history = try {
                hub(session.machineId).followSession(session.sessionId, CHAT_LIMIT.toUInt(), follower)
            } catch (e: HubException) {
                synchronized(lock) { if (followers[session] === follower) followers.remove(session) }
                throw e
            }
            synchronized(lock) {
                if (followers[session] !== follower) return
                var messages = if (follower.clearedEarly) emptyList() else history
                for (message in follower.early.orEmpty()) messages = messages.with(message)
                follower.early = null
                if (resuming.remove(session) && messages.isEmpty()) {
                    follower.expects()
                } else {
                    conversations.value += session to messages.takeLast(CHAT_LIMIT)
                }
            }
        }
    }

    /** What this phone and the machine know of what may be wrong; null while nothing here connects to it. */
    suspend fun diagnose(machineId: String): Diagnosis? = synchronized(lock) { connections[machineId]?.hub }?.diagnose()

    /** The devices paired with the machine, and when each was last there. */
    @Throws(HubException::class)
    suspend fun devices(machineId: String): List<DeviceInfo> = hub(machineId).devices()

    /** Asks the machine what is left of its agents' limits and what they paid, into [usage]. What it said last stands when it cannot answer. */
    suspend fun askUsage(machineId: String) {
        val hub = synchronized(lock) { connections[machineId]?.hub } ?: return
        val answer = try {
            hub.usageAnswer(ZoneId.systemDefault().id)
        } catch (_: HubException) {
            return
        }
        synchronized(lock) {
            if (connections[machineId]?.hub !== hub) return
            val said = MachineUsage(machineId, answer, (System.currentTimeMillis() / 1000).toULong())
            told.update { all -> all.filterNot { it.machine == machineId } + said }
        }
    }

    /** Tells the machine its notice numbered [notice] was seen here, so every device withdraws it. */
    suspend fun seenNotice(machineId: String, notice: ULong) {
        try {
            hub(machineId).seenNotice(notice)
        } catch (_: HubException) {
            // The connection is down: the notifications elsewhere stay.
        }
    }

    private fun hub(machineId: String): Hub =
        synchronized(lock) { connections[machineId]?.hub } ?: throw HubException.Closed(about(machineId))

    /** Why nothing can be asked of the machine; empty for one that is gone, whose pages leave. */
    private fun about(machineId: String): String = state.value.find { it.id == machineId }?.let(describe).orEmpty()

    /** Guarded by [lock]. */
    private fun connect(id: String, login: String, ssh: SshSignIn?, on: Boolean) {
        val observer = if (on && machineIn(login) != null) Observer(id) else null
        val connection = Connection(login, ssh, observer)
        connections[id] = connection
        if (observer == null) return
        if (ssh == null) {
            connection.hub = Hub.connect(login, phone.device, observer).also(yours::attach)
            return
        }
        // Unlocking a key takes a moment by design.
        scope.launch {
            val auth = sshKeys.auth(ssh)
            synchronized(lock) {
                if (connections[id] !== connection) return@launch
                if (auth == null) {
                    update(id) { it.copy(status = Status.SignInRefused) }
                } else {
                    connection.hub = Hub.newSsh(login, sshKeys.target(ssh), auth, phone.device, observer).also(yours::attach)
                }
            }
        }
    }

    private fun Connection.close(machineId: String) {
        observer?.active = false
        hub?.destroy()
        incoming.tryEmit(HubEvent.LetGo(machineId))
    }

    /** What was heard from the machine and holds no longer. */
    private fun forget(machineId: String) {
        asking.update { asks -> asks.filterNot { it.machineId == machineId } }
        told.update { all -> all.filterNot { it.machine == machineId } }
        conversations.value = conversations.value.filterKeys { it.machineId != machineId }
        followers.keys.removeAll { it.machineId == machineId }
    }

    /** The conversation with [message] in it: added in its place, or replacing the one with its number. */
    private fun List<ChatMessage>.with(message: ChatMessage): List<ChatMessage> {
        val updated = toMutableList()
        val at = updated.indexOfLast { it.seq <= message.seq }
        if (at >= 0 && updated[at].seq == message.seq) updated[at] = message else updated.add(at + 1, message)
        return updated.takeLast(CHAT_LIMIT)
    }

    /** Hears one session's conversation for [followSession]. Called on the client core's threads. */
    private inner class SessionFollower(private val session: SessionKey) : SessionChatListener {
        /** What arrived before the history it goes on from; null once the history is in. Guarded by [lock]. */
        var early: MutableList<ChatMessage>? = mutableListOf()

        /** The conversation was started over before the history arrived, so the history is out of date. */
        var clearedEarly = false

        /** What arrived since the conversation was started over and is not shown yet; null while nothing was. Guarded by [lock]. */
        private var anew: List<ChatMessage>? = null

        /** The conversation is on its way: until it is there, what is known of it stays. */
        fun expects() {
            anew = emptyList()
            showAnew(RESUMED_MILLIS)
        }

        /** The messages that hold now follow one by one: they take the place of the old ones together. */
        private fun showAnew(within: Long) = scope.launch {
            delay(within)
            synchronized(lock) {
                val fresh = anew ?: return@launch
                anew = null
                if (followers[session] === this@SessionFollower) conversations.value += session to fresh
            }
        }

        override fun message(message: ChatMessage) {
            synchronized(lock) {
                if (followers[session] !== this) return
                val waiting = early
                val fresh = anew
                if (waiting != null) {
                    waiting += message
                } else if (fresh != null) {
                    anew = fresh.with(message)
                    if (fresh.isEmpty()) showAnew(ANEW_MILLIS)
                } else {
                    conversations.value += session to conversations.value[session].orEmpty().with(message)
                }
            }
        }

        override fun cleared() {
            synchronized(lock) {
                if (followers[session] !== this) return
                val waiting = early
                if (waiting != null) {
                    waiting.clear()
                    clearedEarly = true
                    return
                }
                val alone = anew == null
                anew = emptyList()
                if (alone) showAnew(ANEW_MILLIS)
            }
        }
    }

    /** The phone is in another [place]: what its machines' silence means changes with it. */
    fun placeChanged(place: Place) {
        synchronized(lock) {
            this.place = place
            state.value = state.value.map { it.seenFrom(place) }
        }
    }

    /** Looks once whether the machine is reached at its Tailscale address, too. */
    suspend fun tryAnywhere(id: String) {
        val login = synchronized(lock) { connections[id]?.login } ?: return
        if (reachesFromAnywhere(login, phone.device)) synchronized(lock) { update(id) { it.copy(proven = true) } }
    }

    private fun update(id: String, change: (MachineState) -> MachineState) {
        state.value = state.value.map { if (it.id == id) change(it).seenFrom(place) else it }
    }

    private fun persist() {
        val saved = state.value.map {
            val connection = connections.getValue(it.id)
            SavedMachine(it.id, connection.login, it.localName, it.hubName, connection.ssh, it.on, it.awaySince)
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
                // The core stops trying in these states, so what it last
                // reported will not be refreshed.
                val over = when (status) {
                    Status.Rejected, is Status.Untrusted, is Status.HostKeyChanged, Status.SignInRefused -> true
                    else -> false
                }
                val before = state.value.first { it.id == id }
                val away = when {
                    status is Status.Connected -> null
                    status is Status.Connecting -> before.awaySince
                    else -> before.awaySince ?: System.currentTimeMillis()
                }
                update(id) {
                    it.copy(
                        status = status,
                        snapshot = it.snapshot.takeUnless { over },
                        route = it.route.takeIf { status is Status.Connected },
                        awaySince = away,
                    )
                }
                if (away != before.awaySince) persist()
                if (status is Status.Connected) before.hub?.let(yours::letIn)
                // The machine hears of it, too, and says so in its own guide.
                if (status is Status.Connected && before.anywhere && before.ssh == null && place.tailscale) scope.launch { tryAnywhere(id) }
                val machine = state.value.first { it.id == id }
                if (status !is Status.Connecting) {
                    // The log has what was said, too, for whoever is to find out why.
                    val said = (status as? Status.Retrying)?.reason
                    log.add(machine.name, listOfNotNull(describe(machine), said).joinToString(" · "), failed = status !is Status.Connected)
                }
                if (over) forget(id)
            }
        }

        override fun machineChanged(machine: Machine) {
            synchronized(lock) {
                if (!active) return
                val name = nameBeside(id, machine.name)
                val renamed = state.value.first { it.id == id }.hubName != name
                update(id) { it.copy(hubName = name, snapshot = machine) }
                if (renamed) persist()
            }
        }

        override fun notice(notice: Notice) {
            incoming.tryEmit(HubEvent.Noticed(id, notice))
        }

        override fun noticesSeen(notices: List<ULong>) {
            incoming.tryEmit(HubEvent.NoticesSeen(id, notices))
        }

        override fun routeChanged(route: Route) {
            synchronized(lock) { if (active) update(id) { it.copy(route = route, proven = it.proven || (route as? Route.Peer)?.tailscale == true) } }
        }

        /** The machine is found elsewhere from now on. */
        override fun loginChanged(login: String) {
            synchronized(lock) {
                if (!active) return
                connections[id]?.login = login
                update(id) { it.copy(addresses = linkAddresses(login)) }
                persist()
            }
        }

        /** Only of interest where the code was shown. */
        override fun deviceAdded(device: DeviceAdded) = Unit

        override fun introduced(machines: List<Introduced>) {
            if (synchronized(lock) { active }) comeAlong(id, machines)
        }

        /** Only a computer lets a machine in both ways: a phone has none of its own. */
        override fun letBack(back: Introduced) = Unit

        override fun asked(ask: WantsIn?) {
            synchronized(lock) {
                if (!active) return
                asking.update { asks -> asks.filterNot { it.machineId == id } + listOfNotNull(ask?.let { Asks(id, it) }) }
            }
        }

        /** Only computers are found nearby. */
        override fun visible(peer: String?) = Unit
    }
}
