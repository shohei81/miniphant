package dev.miniphant.app

import java.io.File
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
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.Approval
import uniffi.mphant_ffi.ArchiveException
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Changes
import uniffi.mphant_ffi.FileText
import uniffi.mphant_ffi.Folder
import uniffi.mphant_ffi.BrowserInput
import uniffi.mphant_ffi.BrowserListener
import uniffi.mphant_ffi.BotRole
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.CreatedBot
import uniffi.mphant_ffi.ConnectionCheck
import uniffi.mphant_ffi.Connector
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.EngineUsage
import uniffi.mphant_ffi.Hub
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.HubObserver
import uniffi.mphant_ffi.ImportOutcome
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.Routine
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionChatListener
import uniffi.mphant_ffi.SkillInfo
import uniffi.mphant_ffi.SignIn
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.TransferObserver
import uniffi.mphant_ffi.VoiceSettings
import uniffi.mphant_ffi.pairingLinkAddress
import uniffi.mphant_ffi.pairingLinkRelay

/** A session on one of the paired machines. */
data class SessionKey(val machineId: String, val sessionId: String)

/** A bot on one of the paired machines. */
data class BotKey(val machineId: String, val name: String)

/** Something waiting for the user's decision on one of the paired machines. */
data class ApprovalKey(val machineId: String, val id: ULong)

/** A paired machine as the UI sees it. Deliberately without the pairing link. */
/** The first protocol whose hubs show a session's files and changes. */
private const val FILES_SINCE = 14u

/** The first protocol whose hubs let a bot's skills be chosen. */
private const val SKILLS_SINCE = 16u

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
    /**
     * The number of the hub's last list of [bots], the lists of every hub
     * numbered as they come: one numbered higher came later, so a list sent
     * after an answer is told from one sent before it.
     */
    val botLists: Int = 0,
    /** What waits for a decision on this machine, kept and dropped like [snapshot]. */
    val approvals: List<Approval>,
    /** The relay chosen for this machine on this phone, used over [hubRelay]. */
    val relay: String? = null,
    /** The relay the machine's link names, which its hub keeps current. */
    val hubRelay: String? = null,
) {
    val name: String get() = localName ?: hubName ?: address
    val sessions: List<Session> get() = snapshot?.sessions.orEmpty()

    /** The hub said this phone may watch and read but not type or manage bots. */
    val readOnly: Boolean get() = snapshot?.control == false

    /** The hub shows a session's files and changes (protocol 14). */
    val showsFiles: Boolean get() = (snapshot?.protocol ?: 0u) >= FILES_SINCE

    /** The hub lets each bot's skills be chosen (protocol 16). */
    val choosesSkills: Boolean get() = (snapshot?.protocol ?: 0u) >= SKILLS_SINCE

    /** Prompts, keys and bot management can be sent right now. */
    val controllable: Boolean get() = status is Status.Connected && snapshot?.control == true
}

/** Something a hub reported that is over once it has been shown. */
sealed interface HubEvent {
    /** A bot or device on [machineId] wants the user to see [notice]. */
    class Noticed(val machineId: String, val notice: Notice) : HubEvent

    /** [bot] finished answering its message numbered [seq]; everything it said is in its chat. */
    class Answered(val bot: BotKey, val seq: ULong) : HubEvent

    /** [bot]'s conversation was seen down to the message numbered [seq], on this device or another. */
    class ChatSeen(val bot: BotKey, val seq: ULong) : HubEvent

    /** The notices with these ids, from [machineId], were seen on some device. */
    class NoticesSeen(val machineId: String, val notices: List<ULong>) : HubEvent
}

/** The receiving end of a voice call. Called on the client core's threads. */
interface CallLine {
    /** The next piece of what the bot says, in the format of [HubRepository.sendCallAudio]. */
    fun audio(machineId: String, audio: ByteArray)

    /** The user spoke over the bot: what was not played yet is not to be played. */
    fun interrupted(machineId: String)

    /** The call is over without this phone having ended it. */
    fun ended(machineId: String, reason: String?)
}

/** How many messages of a conversation are loaded and kept. */
const val CHAT_LIMIT = 200

/** Keeps one live [Hub] per paired machine and publishes what they report. */
class HubRepository(
    private val store: MachineStore,
    private val scope: CoroutineScope,
) {
    private class Connection(var link: String, val hub: Hub, val observer: Observer)

    /** Guards [connections] and every write to [state]. */
    private val lock = Any()
    private val connections = HashMap<String, Connection>()
    private val state = MutableStateFlow(emptyList<MachineState>())

    /** How many lists of bots the hubs have sent, numbering each [MachineState.botLists]. Guarded by [lock]. */
    private var listsHeard = 0

    private val conversations = MutableStateFlow(emptyMap<BotKey, List<ChatMessage>>())

    private val sessionConversations = MutableStateFlow(emptyMap<SessionKey, List<ChatMessage>>())

    /** How many views show each session's conversation. Guarded by [lock]. */
    private val watched = HashMap<SessionKey, Int>()

    /** Who hears each followed session's conversation; a replaced one is not listened to. Guarded by [lock]. */
    private val followers = HashMap<SessionKey, SessionFollower>()

    /** Following and leaving a session take turns, so a late leave cannot undo a follow. */
    private val sessionTurns = Mutex()

    /** The listener of each bot's browser a view shows. Guarded by [lock]. */
    private val browserViews = HashMap<BotKey, BrowserListener>()

    /** Watching and leaving a browser take turns, so a late leave cannot undo a watch. */
    private val browserTurns = Mutex()

    private val holding = MutableStateFlow(emptySet<BotKey>())

    private val warnings = MutableStateFlow(emptyMap<BotKey, String>())

    // The hub reports these once, so a few are buffered rather than lost
    // while the collector is busy with an earlier one.
    private val incoming = MutableSharedFlow<HubEvent>(extraBufferCapacity = 16)

    /** One thread, so saves reach the disk in the order they were made. */
    private val writer = Dispatchers.IO.limitedParallelism(1)

    val machines: StateFlow<List<MachineState>> = state.asStateFlow()

    /**
     * Each bot's conversation as far as it is known: what [loadChat] fetched
     * and every message the hub sent since, oldest first.
     */
    val chats: StateFlow<Map<BotKey, List<ChatMessage>>> = conversations.asStateFlow()

    /**
     * The conversation of each session a view [watchSession]es, as far as
     * [followSession] fetched it and the hub sent since, oldest first.
     */
    val sessionChats: StateFlow<Map<SessionKey, List<ChatMessage>>> = sessionConversations.asStateFlow()
    val events: SharedFlow<HubEvent> = incoming.asSharedFlow()

    /** The bots' browsers this phone took over and has not handed back; the hub lets go when the connection ends. */
    val takenOver: StateFlow<Set<BotKey>> = holding.asStateFlow()

    /**
     * What the hub warned about a bot this phone just made or changed, e.g.
     * an engine that is not installed; the bot was made all the same. Shown
     * above its conversation until [dismissBotWarning].
     */
    val botWarnings: StateFlow<Map<BotKey, String>> = warnings.asStateFlow()

    fun dismissBotWarning(bot: BotKey) {
        warnings.value -= bot
    }

    private fun warned(bot: BotKey, warning: String?) {
        warnings.value = if (warning == null) warnings.value - bot else warnings.value + (bot to warning)
    }

    /** Where a call's sound and its end are delivered. Audio is too frequent and too urgent for a flow. */
    @Volatile
    var callLine: CallLine? = null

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
                    approvals = emptyList(),
                    relay = saved.relay,
                    hubRelay = pairingLinkRelay(saved.link),
                )
                connect(saved.id, saved.link, saved.relay)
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
                approvals = emptyList(),
                relay = existing?.relay,
                hubRelay = pairingLinkRelay(link),
            )
            connections.remove(machine.id)?.close()
            forgetChats(machine.id)
            state.value =
                if (existing == null) {
                    state.value + machine
                } else {
                    state.value.map { if (it.id == machine.id) machine else it }
                }
            connect(machine.id, link, machine.relay)
            persist()
        }
    }

    fun rename(id: String, localName: String?) {
        synchronized(lock) {
            update(id) { it.copy(localName = localName) }
            persist()
        }
    }

    /**
     * Reaches the machine through the relay [host] (as [relayHost] cleans it
     * up) instead of the one its hub names, or through that one again when
     * [host] is null. For a hub that moved while this phone could not hear it.
     */
    fun setRelay(id: String, host: String?) {
        synchronized(lock) {
            connections[id]?.hub?.setRelay(host)
            update(id) { it.copy(relay = host) }
            persist()
        }
    }

    /**
     * Connects to the machine once more, apart from its live connection, from
     * whatever network the phone is on now: the route and access it got, or
     * what to check. A success also retries the live connection at once.
     */
    suspend fun checkConnection(id: String): ConnectionCheck {
        val (connection, link, relay) = synchronized(lock) {
            val connection = connections[id] ?: throw HubException.Closed("this machine is no longer paired")
            Triple(connection, connection.link, state.value.find { it.id == id }?.relay)
        }
        val check = uniffi.mphant_ffi.checkConnection(link, relay)
        if (check is ConnectionCheck.Reached) connection.hub.reconnect()
        return check
    }

    fun remove(id: String) {
        synchronized(lock) {
            connections.remove(id)?.close()
            forgetChats(id)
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

    /**
     * Opens a session in herdr on the machine, in [cwd], running [harness]
     * (`claude`, `codex`, ...) or a plain shell when null. Returns it.
     */
    @Throws(HubException::class)
    suspend fun openSession(machineId: String, cwd: String, harness: String?): SessionKey =
        SessionKey(machineId, hub(machineId).openSession(cwd, harness, null).session)

    /** What [session] asks now, read from its terminal; null when it waits for nothing. */
    @Throws(HubException::class)
    suspend fun question(session: SessionKey): Question? =
        hub(session.machineId).question(session.sessionId)

    /** Presses [keys] in [session] if it still asks the question [seen], which the hub reads again first. */
    @Throws(HubException::class)
    suspend fun answer(session: SessionKey, seen: String, keys: List<String>): Answered =
        hub(session.machineId).answer(session.sessionId, seen, keys)

    @Throws(HubException::class)
    suspend fun keys(session: SessionKey, keys: List<String>) =
        hub(session.machineId).keys(session.sessionId, keys)

    /** One folder of [session]'s working folder, [path] relative to it; refused by hubs before protocol 14. */
    @Throws(HubException::class)
    suspend fun folder(session: SessionKey, path: String): Folder =
        hub(session.machineId).files(session.sessionId, path)

    /** A file of [session]'s working folder, [path] relative to it. */
    @Throws(HubException::class)
    suspend fun file(session: SessionKey, path: String): FileText =
        hub(session.machineId).readFile(session.sessionId, path)

    /** What changed in [session]'s folder: its working tree against HEAD, or during [turn]. */
    @Throws(HubException::class)
    suspend fun changes(session: SessionKey, turn: UInt?): Changes =
        hub(session.machineId).diff(session.sessionId, turn)

    /** Opens a shell in a new herdr pane beside [session]'s, in its folder, on its machine. */
    @Throws(HubException::class)
    suspend fun openPane(session: SessionKey) = hub(session.machineId).openPane(session.sessionId)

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
            sessionTurns.withLock {
                val hub = synchronized(lock) {
                    // Watched again in the meantime, e.g. after a rotation.
                    if (session in watched) return@withLock
                    followers.remove(session)
                    sessionConversations.value -= session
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
        sessionTurns.withLock {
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
                sessionConversations.value += session to messages.takeLast(CHAT_LIMIT)
            }
        }
    }

    @Throws(HubException::class)
    suspend fun engines(machineId: String): List<EngineChoice> = hub(machineId).engines()

    /** How much of each engine's usage windows is used on the machine; refused by hubs before protocol 11. */
    suspend fun usage(machineId: String): List<EngineUsage> = hub(machineId).usage()

    /** The machine's catalogue of connectors with where each stands, then the apps written by hand. */
    @Throws(HubException::class)
    suspend fun connectors(machineId: String): List<Connector> = hub(machineId).connectors()

    @Throws(HubException::class)
    suspend fun addConnector(machineId: String, connector: String) = hub(machineId).addConnector(connector)

    /** Stops a connector; with [forget] its keys and sign-in leave the machine's vault too. */
    @Throws(HubException::class)
    suspend fun removeConnector(machineId: String, connector: String, forget: Boolean) =
        hub(machineId).removeConnector(connector, forget)

    /** Puts what the user typed for one of a connector's secrets into the machine's vault. */
    @Throws(HubException::class)
    suspend fun setConnectorSecret(machineId: String, connector: String, key: String, secret: String) =
        hub(machineId).setConnectorSecret(connector, key, secret)

    @Throws(HubException::class)
    suspend fun signIn(machineId: String, connector: String): SignIn = hub(machineId).signIn(connector)

    /** Hands the machine the address the browser was sent back to at the end of a sign-in. */
    @Throws(HubException::class)
    suspend fun finishSignIn(machineId: String, connector: String, redirect: String) =
        hub(machineId).finishSignIn(connector, redirect)

    /** Returns when the sign-in under way ends well; throws why it did not. */
    @Throws(HubException::class)
    suspend fun awaitSignIn(machineId: String, connector: String) = hub(machineId).awaitSignIn(connector)

    /** Starts the connector and asks it for its tools; throws what went wrong. */
    @Throws(HubException::class)
    suspend fun checkConnector(machineId: String, connector: String) = hub(machineId).checkConnector(connector)

    /** Chooses what [bot] may use; null for every connector, now and later. */
    @Throws(HubException::class)
    suspend fun setBotConnectors(bot: BotKey, connectors: List<String>?) =
        hub(bot.machineId).setBotConnectors(bot.name, connectors)

    /** The skills on the machine; refused by hubs before protocol 16. */
    @Throws(HubException::class)
    suspend fun skills(machineId: String): List<SkillInfo> = hub(machineId).skills()

    /** Chooses the skills [bot] may follow; null for every one, now and later. */
    @Throws(HubException::class)
    suspend fun setBotSkills(bot: BotKey, skills: List<String>?) = hub(bot.machineId).setBotSkills(bot.name, skills)

    /** What [bot] remembers, its `MEMORY.md`. */
    @Throws(HubException::class)
    suspend fun memory(bot: BotKey): String = hub(bot.machineId).memory(bot.name)

    /** Replaces what [bot] remembers. */
    @Throws(HubException::class)
    suspend fun setMemory(bot: BotKey, text: String) = hub(bot.machineId).setMemory(bot.name, text)

    /** What every bot on the machine is told about the user, its `USER.md`. */
    @Throws(HubException::class)
    suspend fun userNotes(machineId: String): String = hub(machineId).userNotes()

    @Throws(HubException::class)
    suspend fun setUserNotes(machineId: String, text: String) = hub(machineId).setUserNotes(text)

    /**
     * Has the hub pack [bot] into an archive written to [to] on this phone.
     * [progress] hears how many of how many bytes arrived. Returns the size.
     */
    @Throws(HubException::class, ArchiveException::class)
    suspend fun exportBot(bot: BotKey, to: File, progress: (done: Long, total: Long) -> Unit): Long =
        hub(bot.machineId).exportBot(bot.name, to.path, Progress(progress)).toLong()

    /** Sends the archive [from] to the machine to make a bot of it; see [Hub.importBot]. */
    @Throws(HubException::class, ArchiveException::class)
    suspend fun importBot(
        machineId: String,
        from: File,
        name: String?,
        replace: Boolean,
        trust: Boolean,
        progress: (done: Long, total: Long) -> Unit,
    ): ImportOutcome = hub(machineId).importBot(from.path, name, replace, trust, Progress(progress))

    private class Progress(private val report: (Long, Long) -> Unit) : TransferObserver {
        override fun progress(done: ULong, total: ULong) = report(done.toLong(), total.toLong())
    }

    /** Puts a secret, e.g. a model provider's API key, into the hub's vault. It cannot be read back. */
    @Throws(HubException::class)
    suspend fun setSecret(machineId: String, name: String, secret: String) =
        hub(machineId).setSecret(name, secret)

    /** The roles a new bot on the machine can start from, in the hub's order. */
    @Throws(HubException::class)
    suspend fun roles(machineId: String): List<BotRole> = hub(machineId).roles()

    /**
     * Makes a bot from [role], titled [title] and named [name] (after the
     * role when null); the hub chooses what answers, unless [engine] says. [routines] are those of the role left
     * on; with [start] the bot does the role's first thing at once.
     */
    @Throws(HubException::class)
    suspend fun createBotFromRole(
        machineId: String,
        role: String,
        name: String?,
        title: String,
        engine: String?,
        about: String?,
        routines: List<String>,
        start: Boolean,
    ): CreatedBot = hub(machineId).createBotFromRole(role, name, title, engine, null, about, routines, start)

    /**
     * Makes a bot asked to be called [name] and returns it as the hub lists
     * it, which what the hub warned about it is kept under.
     */
    @Throws(HubException::class)
    suspend fun createBot(
        machineId: String,
        name: String,
        title: String,
        engine: String,
        model: String?,
        cwd: String?,
        instructions: String,
    ): BotKey {
        val before = botNames(machineId)
        val warning = hub(machineId).createBot(name, title, engine, model, cwd, instructions)
        val bot = BotKey(machineId, madeBotName(name, before, botNames(machineId)))
        warned(bot, warning)
        return bot
    }

    private fun botNames(machineId: String): List<String> =
        state.value.find { it.id == machineId }?.bots.orEmpty().map { it.name }

    /** Replaces everything about [bot] but its name, memory, routines and conversation. */
    @Throws(HubException::class)
    suspend fun editBot(
        bot: BotKey,
        title: String,
        engine: String,
        model: String?,
        cwd: String?,
        instructions: String,
    ) = warned(bot, hub(bot.machineId).editBot(bot.name, title, engine, model, cwd, instructions))

    @Throws(HubException::class)
    suspend fun instructions(bot: BotKey): String = hub(bot.machineId).instructions(bot.name)

    @Throws(HubException::class)
    suspend fun removeBot(bot: BotKey) {
        hub(bot.machineId).removeBot(bot.name)
        warnings.value -= bot
    }

    /**
     * Shows [bot]'s open browser: [listener] gets its pictures, the next one
     * after [frameSeen]. One browser per machine at a time; pair with
     * [leaveBrowser]. Call again after a reconnect.
     */
    @Throws(HubException::class)
    suspend fun watchBrowser(bot: BotKey, listener: BrowserListener) {
        browserTurns.withLock {
            synchronized(lock) { browserViews[bot] = listener }
            hub(bot.machineId).watchBrowser(bot.name, listener)
        }
    }

    /** The view that showed [bot]'s browser with [listener] is gone; unless another took its place, the pictures stop. */
    fun leaveBrowser(bot: BotKey, listener: BrowserListener) {
        scope.launch {
            browserTurns.withLock {
                val hub = synchronized(lock) {
                    if (browserViews[bot] !== listener) return@withLock
                    browserViews.remove(bot)
                    connections[bot.machineId]?.hub
                } ?: return@withLock
                try {
                    hub.leaveBrowser(bot.name)
                } catch (_: HubException) {
                    // Gone with the connection, which ends the watching as well.
                }
            }
        }
    }

    /** The picture numbered [seq] of [bot]'s browser is on screen; the next may come. */
    @Throws(HubException::class)
    suspend fun frameSeen(bot: BotKey, seq: ULong) = hub(bot.machineId).frameSeen(bot.name, seq)

    /** Takes [bot]'s browser over, opening it if it is closed; the bot waits until [handBack]. */
    @Throws(HubException::class)
    suspend fun takeOver(bot: BotKey) {
        hub(bot.machineId).takeOver(bot.name)
        holding.value += bot
    }

    /** Puts a tap, a scroll, a key, text or an address into the browser taken over. */
    @Throws(HubException::class)
    suspend fun browserInput(bot: BotKey, input: BrowserInput) = hub(bot.machineId).browserInput(bot.name, input)

    /**
     * Gives [bot]'s browser back to it, also when the view that had it is
     * already gone. The hub always takes it back; a connection that is down
     * gave it back already.
     */
    fun handBack(bot: BotKey) {
        holding.value -= bot
        scope.launch {
            try {
                hub(bot.machineId).handBack(bot.name)
            } catch (_: HubException) {
                // As said above.
            }
        }
    }

    /** Closes [bot]'s browser and deletes its profile: the sites it was signed in to forget it. */
    @Throws(HubException::class)
    suspend fun forgetBrowser(bot: BotKey) {
        hub(bot.machineId).forgetBrowser(bot.name)
        holding.value -= bot
    }

    /**
     * Fetches the end of [bot]'s conversation into [chats]. Messages the hub
     * pushed while the answer was on its way are kept on top of it.
     */
    @Throws(HubException::class)
    suspend fun loadChat(bot: BotKey) {
        val history = hub(bot.machineId).history(bot.name, CHAT_LIMIT.toUInt())
        synchronized(lock) {
            val merged = history.associateByTo(LinkedHashMap()) { it.seq }
            for (pushed in conversations.value[bot].orEmpty()) {
                val fetched = merged[pushed.seq]
                if (fetched == null || pushed.supersedes(fetched)) merged[pushed.seq] = pushed
            }
            conversations.value += bot to merged.values.sortedBy { it.seq }.takeLast(CHAT_LIMIT)
        }
    }

    /** Returns once the hub has taken the message; it and the reply arrive in [chats]. */
    @Throws(HubException::class)
    suspend fun say(bot: BotKey, text: String) = hub(bot.machineId).say(bot.name, text)

    /**
     * Tells the machine [bot]'s conversation was seen down to the message
     * numbered [seq], so every device withdraws what it notified about it.
     * Hubs before protocol 4 do not know it, and nothing else depends on it.
     */
    suspend fun seen(bot: BotKey, seq: ULong) {
        try {
            hub(bot.machineId).seen(bot.name, seq)
        } catch (_: HubException) {
            // Too old, or the connection is down: the notifications elsewhere stay.
        }
    }

    /** Tells the machine its notice numbered [notice] was seen here; see [seen]. Id 0 is an older hub's. */
    suspend fun seenNotice(machineId: String, notice: ULong) {
        if (notice == 0uL) return
        try {
            hub(machineId).seenNotice(notice)
        } catch (_: HubException) {
            // As with seen.
        }
    }

    /** Interrupts what [bot] is doing. */
    @Throws(HubException::class)
    suspend fun stop(bot: BotKey) = hub(bot.machineId).stop(bot.name)

    /** Puts [bot]'s harness in one of its permission modes from its next turn on. */
    suspend fun setBotMode(bot: BotKey, mode: String) = hub(bot.machineId).setBotMode(bot.name, mode)

    /**
     * Has [bot] answer again the message that ended in the problem message
     * numbered [problem], without the user saying it again. Returns once the
     * hub has taken it; the answer arrives in [chats].
     */
    @Throws(HubException::class)
    suspend fun retry(bot: BotKey, problem: ULong) {
        hub(bot.machineId).retry(bot.name, problem)
    }

    /** What the hub kept about the problem message numbered [problem]: the error as it saw it, without keys. */
    @Throws(HubException::class)
    suspend fun problemDetail(bot: BotKey, problem: ULong): String =
        hub(bot.machineId).problemDetail(bot.name, problem)

    /** Starts [bot]'s conversation over. The bot keeps what it remembered. */
    @Throws(HubException::class)
    suspend fun newChat(bot: BotKey) = hub(bot.machineId).newChat(bot.name)

    @Throws(HubException::class)
    suspend fun decide(approval: ApprovalKey, allow: Boolean) =
        hub(approval.machineId).decide(approval.id, allow)

    @Throws(HubException::class)
    suspend fun setRoutine(bot: BotKey, routine: Routine) = hub(bot.machineId).setRoutine(bot.name, routine)

    @Throws(HubException::class)
    suspend fun removeRoutine(bot: BotKey, routine: String) = hub(bot.machineId).removeRoutine(bot.name, routine)

    /** The speech-to-speech model the machine's bots are called with; null when none is chosen. */
    @Throws(HubException::class)
    suspend fun voice(machineId: String): VoiceSettings? = hub(machineId).voice()

    /** Chooses the voice model, or with null none, after which calls cannot be placed. */
    @Throws(HubException::class)
    suspend fun setVoice(machineId: String, voice: VoiceSettings?) = hub(machineId).setVoice(voice)

    /**
     * Places a voice call with [bot]. From its return on, the microphone
     * goes to [sendCallAudio] and the bot's voice arrives at [callLine].
     */
    @Throws(HubException::class)
    suspend fun startCall(bot: BotKey) = hub(bot.machineId).startCall(bot.name)

    /** Hangs up the call on the machine. */
    @Throws(HubException::class)
    suspend fun endCall(machineId: String) = hub(machineId).endCall()

    /**
     * Hands over what the microphone heard: mono 16-bit samples at
     * [callSampleRate], a few hundredths of a second at a time. Returns at
     * once, and does nothing once the machine is gone.
     */
    fun sendCallAudio(machineId: String, audio: ByteArray) {
        synchronized(lock) { connections[machineId]?.hub }?.sendCallAudio(audio)
    }

    private fun hub(machineId: String): Hub =
        synchronized(lock) { connections[machineId]?.hub }
            ?: throw HubException.Closed("this machine is no longer paired")

    private fun connect(id: String, link: String, relay: String?) {
        val observer = Observer(id)
        val hub = Hub.connect(link, observer)
        if (relay != null) hub.setRelay(relay)
        connections[id] = Connection(link, hub, observer)
    }

    private fun Connection.close() {
        observer.active = false
        hub.destroy()
    }

    private fun forgetChats(machineId: String) {
        conversations.value = conversations.value.filterKeys { it.machineId != machineId }
        sessionConversations.value = sessionConversations.value.filterKeys { it.machineId != machineId }
        followers.keys.removeAll { it.machineId == machineId }
        holding.value = holding.value.filterTo(HashSet()) { it.machineId != machineId }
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

        override fun message(message: ChatMessage) {
            synchronized(lock) {
                if (followers[session] !== this) return
                val waiting = early
                if (waiting != null) {
                    waiting += message
                } else {
                    sessionConversations.value += session to sessionConversations.value[session].orEmpty().with(message)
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
                } else {
                    sessionConversations.value += session to emptyList()
                }
            }
        }
    }

    /**
     * Two versions of one message: the bot's text only grows while it writes,
     * and an action only ever goes from running to done.
     */
    private fun ChatMessage.supersedes(other: ChatMessage): Boolean =
        if (done != other.done) done else text.length >= other.text.length

    private fun update(id: String, change: (MachineState) -> MachineState) {
        state.value = state.value.map { if (it.id == id) change(it) else it }
    }

    private fun persist() {
        val saved = state.value.map {
            SavedMachine(it.id, connections.getValue(it.id).link, it.localName, it.hubName, it.relay)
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
                        approvals = if (over) emptyList() else it.approvals,
                    )
                }
                if (over) forgetChats(id)
                // The hub lets go of a browser taken over when the connection ends.
                if (status !is Status.Connected) holding.value = holding.value.filterTo(HashSet()) { it.machineId != id }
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
                if (!active) return
                update(id) { it.copy(bots = bots, botLists = ++listsHeard) }
                // A removed bot's conversation is gone on the hub as well.
                conversations.value = conversations.value.filterKeys { chat ->
                    chat.machineId != id || bots.any { it.name == chat.name }
                }
                warnings.value = standingWarnings(warnings.value, id, bots.map { it.name })
            }
        }

        override fun approvalsChanged(approvals: List<Approval>) {
            synchronized(lock) {
                if (active) update(id) { it.copy(approvals = approvals) }
            }
        }

        override fun notice(notice: Notice) {
            incoming.tryEmit(HubEvent.Noticed(id, notice))
        }

        override fun chatMessage(bot: String, message: ChatMessage) {
            synchronized(lock) {
                if (!active) return
                val key = BotKey(id, bot)
                conversations.value += key to conversations.value[key].orEmpty().with(message)
            }
        }

        override fun chatAnswered(bot: String, seq: ULong) {
            incoming.tryEmit(HubEvent.Answered(BotKey(id, bot), seq))
        }

        override fun chatSeen(bot: String, seq: ULong) {
            incoming.tryEmit(HubEvent.ChatSeen(BotKey(id, bot), seq))
        }

        override fun noticesSeen(notices: List<ULong>) {
            incoming.tryEmit(HubEvent.NoticesSeen(id, notices))
        }

        /** The hub moved to the relay [link] names: the link is kept in place of the old one. */
        override fun relayChanged(link: String) {
            synchronized(lock) {
                if (!active) return
                connections[id]?.link = link
                update(id) { it.copy(hubRelay = pairingLinkRelay(link)) }
                persist()
            }
        }

        override fun chatCleared(bot: String) {
            synchronized(lock) {
                if (active) conversations.value += BotKey(id, bot) to emptyList()
            }
        }

        override fun callAudio(audio: ByteArray) {
            callLine?.audio(id, audio)
        }

        override fun callInterrupted() {
            callLine?.interrupted(id)
        }

        override fun callEnded(reason: String?) {
            callLine?.ended(id, reason)
        }
    }
}
