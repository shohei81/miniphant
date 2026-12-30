package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.toMutableStateList
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Asks
import dev.miniphant.app.MachineState
import dev.miniphant.app.MiniphantApp
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SshShell
import dev.miniphant.app.Visible
import dev.miniphant.app.main
import dev.miniphant.app.of
import uniffi.mphant_ffi.Status

/** The pages of a session behind its conversation. */
private enum class Part(val key: String) { Screen("screen"), Execution("execution"), Subagents("subagents"), Files("files"), Changes("changes") }

private sealed interface Screen {
    /** The sessions of every machine, and the machines. */
    data object Home : Screen

    /** At first on [machine] and in [folder], where the user came from one. */
    data class NewSession(val machine: String? = null, val folder: String? = null) : Screen

    /** The conversations the agents kept, at first those with [query]. */
    data class Earlier(val query: String) : Screen

    data class Session(val key: SessionKey) : Screen

    data class SessionPart(val part: Part, val key: SessionKey) : Screen

    /** The conversation of a subagent: [key] is its own, below its session's. */
    data class Subagent(val key: SessionKey) : Screen

    /** An agent is installed or signed in to in it; gone when that is over. */
    data class SetUp(val key: SessionKey) : Screen

    data class Machine(val id: String) : Screen

    /** How to reach the machine [id] away from home. */
    data class Anywhere(val id: String) : Screen

    /** The shell over SSH on the machine [id]. */
    data class SshShell(val id: String) : Screen

    /** What may be wrong with the machine [id]. */
    data class Diagnostics(val id: String) : Screen

    /** With the code a machine shows, or its link; [again] is the machine the user means to connect anew, if any. */
    data class AddMachine(val again: String? = null) : Screen

    /** As [machine] is signed in to already, if it is given. */
    data class OverSsh(val machine: String?) : Screen

    /** [machine] was just added, where the user meant [other], if that is not null. */
    data class Connected(val machine: String, val other: String?) : Screen

    data object Settings : Screen

    data class Setting(val page: SettingsPage) : Screen

    /** One of the user's other devices. */
    data class Device(val id: String) : Screen

    /** Also the screen's key for saved state. What a hub chose comes last, as it may hold anything. */
    fun encode(): String =
        when (this) {
            Home -> "home"
            is NewSession -> "new-session|${machine.orEmpty()}|${folder.orEmpty()}"
            is Earlier -> "earlier|$query"
            Settings -> "settings"
            is Setting -> "setting|${page.key}"
            is Device -> "device|$id"
            is Machine -> "machine|$id"
            is Diagnostics -> "diagnostics|$id"
            is Anywhere -> "anywhere|$id"
            is SshShell -> "ssh-shell|$id"
            is AddMachine -> "add-machine|${again.orEmpty()}"
            is OverSsh -> "over-ssh|${machine.orEmpty()}"
            is Connected -> "connected|$machine|${other.orEmpty()}"
            is Session -> "session|${key.machineId}|${key.sessionId}"
            is SetUp -> "set-up|${key.machineId}|${key.sessionId}"
            is Subagent -> "subagent|${key.machineId}|${key.sessionId}"
            is SessionPart -> "${part.key}|${key.machineId}|${key.sessionId}"
        }

    companion object {
        fun decode(text: String): Screen {
            val parts = text.split('|', limit = 3)
            fun key() = SessionKey(parts[1], parts[2])
            Part.entries.find { it.key == parts[0] }?.let { return SessionPart(it, key()) }
            return when (parts[0]) {
                "new-session" -> NewSession(parts[1].ifEmpty { null }, parts[2].ifEmpty { null })
                "earlier" -> Earlier(text.substringAfter('|'))
                "settings" -> Settings
                "setting" -> SettingsPage.entries.find { it.key == parts[1] }?.let(::Setting) ?: Settings
                "device" -> Device(parts[1])
                "machine" -> Machine(parts[1])
                "diagnostics" -> Diagnostics(parts[1])
                "anywhere" -> Anywhere(parts[1])
                "ssh-shell" -> SshShell(parts[1])
                "add-machine" -> AddMachine(parts.getOrNull(1)?.ifEmpty { null })
                "over-ssh" -> OverSsh(parts[1].ifEmpty { null })
                "connected" -> Connected(parts[1], parts.getOrNull(2)?.ifEmpty { null })
                "session" -> Session(key())
                "set-up" -> SetUp(key())
                "subagent" -> Subagent(key())
                // Also a screen an earlier version had.
                else -> Home
            }
        }
    }
}

private val backStackSaver = listSaver<SnapshotStateList<Screen>, String>(
    save = { stack -> stack.map(Screen::encode) },
    restore = { saved -> rooted(saved.map(Screen::decode), Screen.Home).toMutableStateList() },
)

/** What the app was opened for from outside, until the UI has gone there. */
sealed interface Request {
    data class Session(val key: SessionKey) : Request

    /** Not a data class: `toString` must not print the link. */
    class Link(val link: String) : Request
}

/** The whole UI: a back stack of screens over Home. */
@Composable
fun App(app: MiniphantApp, requested: Request?, onRequestShown: () -> Unit) {
    val hubs = app.hubs
    val habits = app.habits
    val backStack = rememberSaveable(saver = backStackSaver) { mutableStateListOf<Screen>(Screen.Home) }
    var page by rememberSaveable { mutableStateOf(HomePage.Sessions) }
    val savedStates = rememberSaveableStateHolder()
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val screen = backStack.last()

    // A screen's saved state can only be dropped for good once the screen has
    // left the composition; before that, the holder may still have a copy
    // from the last time the activity was stopped, and would bring it back
    // when the same screen is opened again.
    val left = remember { mutableStateListOf<String>() }
    LaunchedEffect(left.size) {
        left.forEach(savedStates::removeState)
        left.clear()
    }

    fun back(to: Int) {
        while (backStack.size > maxOf(to, 1)) left += backStack.removeAt(backStack.lastIndex).encode()
    }

    /** The screen shown leaves, with any above it; false if it already had. */
    fun leave(): Boolean {
        val kept = keptWhenLeaving(backStack, screen)
        if (kept == backStack.size) return false
        back(to = kept)
        return true
    }

    fun open(next: Screen) {
        // Two taps can arrive before the first one's screen is there.
        if (backStack.last() != next) backStack += next
    }

    /** The session over Home, whatever was open. */
    fun show(session: SessionKey) {
        back(to = 1)
        open(Screen.Session(session))
    }
    BackHandler(enabled = backStack.size > 1) { leave() }


    /** The machine that was just added over Home, whatever led there. */
    fun connected(machine: String, meant: String?) {
        back(to = 1)
        page = HomePage.Sessions
        open(Screen.Connected(machine, meant.takeIf { it != machine }))
    }

    // What was written to a session that has ended, for the next one that is started.
    var carried by remember { mutableStateOf<SessionKey?>(null) }

    // Like every copy of a link it stays out of saved state.
    var offered by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(requested) {
        when (requested) {
            null -> return@LaunchedEffect
            is Request.Session -> if (backStack.last() != Screen.Session(requested.key)) show(requested.key)
            is Request.Link -> {
                if (backStack.last() !is Screen.AddMachine) open(Screen.AddMachine())
                offered = requested.link
            }
        }
        onRequestShown()
    }

    LifecycleResumeEffect(screen, page) {
        app.notifier.setVisible(
            when (screen) {
                Screen.Home -> Visible.Sessions.takeIf { page == HomePage.Sessions }
                is Screen.Session -> Visible.Detail(screen.key)
                is Screen.SetUp -> Visible.Detail(screen.key)
                is Screen.SessionPart -> Visible.Detail(screen.key).takeIf { screen.part == Part.Screen }
                else -> null
            },
        )
        onPauseOrDispose { app.notifier.setVisible(null) }
    }
    LifecycleResumeEffect(Unit) {
        app.notifier.inFront = true
        onPauseOrDispose { app.notifier.inFront = false }
    }

    savedStates.SaveableStateProvider(screen.encode()) {
        when (screen) {
            Screen.Home -> HomeScreen(
                hubs,
                app.notifier,
                habits,
                app.questions,
                app.drafts,
                app.newVersions,
                machines,
                page,
                { page = it },
                HomeWays(
                    session = { open(Screen.Session(it)) },
                    terminal = { open(Screen.Session(app.shells.of(it))) },
                    agentScreen = { open(Screen.SessionPart(Part.Screen, it)) },
                    changes = { open(Screen.SessionPart(Part.Changes, it)) },
                    machine = { open(Screen.Machine(it)) },
                    anywhere = { open(Screen.Anywhere(it)) },
                    newSession = { open(Screen.NewSession(it)) },
                    newSessionFor = {
                        carried = it
                        open(Screen.NewSession())
                    },
                    addMachine = { open(Screen.AddMachine()) },
                    demo = {
                        hubs.addDemo()
                        page = HomePage.Sessions
                    },
                    settings = { open(Screen.Settings) },
                    earlier = { open(Screen.Earlier(it)) },
                ),
            )

            is Screen.NewSession -> NewSessionScreen(
                hubs,
                habits,
                machines,
                on = screen.machine,
                at = screen.folder,
                onOpened = { opened ->
                    carried?.let { app.drafts.move(it, opened) }
                    carried = null
                    show(opened)
                },
                onSetUp = { open(Screen.SetUp(it)) },
                onBack = {
                    carried = null
                    leave()
                },
            )

            is Screen.Earlier -> EarlierScreen(hubs, habits, machines, screen.query, onOpened = ::show, onBack = { leave() })

            is Screen.SetUp -> SetUpScreen(app, machines, screen.key, onBack = { leave() })

            is Screen.Session -> SessionScreen(
                hubs,
                app.questions,
                habits,
                app.drafts,
                app.sent,
                machines.find { it.id == screen.key.machineId },
                screen.key,
                SessionWays(
                    terminal = { open(Screen.Session(app.shells.of(screen.key))) },
                    agentScreen = { open(Screen.SessionPart(Part.Screen, screen.key)) },
                    execution = { open(Screen.SessionPart(Part.Execution, screen.key)) },
                    subagents = { open(Screen.SessionPart(Part.Subagents, screen.key)) },
                    subagent = { open(Screen.Subagent(screen.key.of(it))) },
                    files = { open(Screen.SessionPart(Part.Files, screen.key)) },
                    changes = { open(Screen.SessionPart(Part.Changes, screen.key)) },
                    open = ::show,
                    quickPrompts = { open(Screen.Setting(SettingsPage.QuickPrompts)) },
                    back = { leave() },
                ),
            )

            is Screen.SessionPart -> SessionPart(app, machines, screen, onSubagent = { open(Screen.Subagent(screen.key.of(it))) }, onBack = { leave() })

            is Screen.Subagent -> SubagentScreen(
                hubs,
                habits,
                app.sent,
                machines.find { it.id == screen.key.machineId },
                screen.key,
                onSubagent = { open(Screen.Subagent(screen.key.main.of(it))) },
                onBack = { leave() },
            )

            is Screen.Machine -> MachineScreen(
                hubs,
                machines.find { it.id == screen.id },
                MachineWays(
                    opened = ::show,
                    newSession = { open(Screen.NewSession(screen.id, it)) },
                    connectAgain = { open(if (hubs.sshOf(screen.id) != null) Screen.OverSsh(screen.id) else Screen.AddMachine(screen.id)) },
                    addMachine = { open(Screen.AddMachine()) },
                    sshShell = { open(Screen.SshShell(screen.id)) },
                    diagnostics = { open(Screen.Diagnostics(screen.id)) },
                    anywhere = { open(Screen.Anywhere(screen.id)) },
                    back = { leave() },
                ),
            )

            is Screen.Diagnostics -> DiagnosticsScreen(hubs, app.notifier, app.outages, machines.find { it.id == screen.id }, onBack = { leave() })

            is Screen.Anywhere -> AnywhereScreen(hubs, app.networks, machines.find { it.id == screen.id }, onBack = { leave() })

            is Screen.SshShell -> {
                val signIn = hubs.sshOf(screen.id)
                val machine = machines.find { it.id == screen.id }
                if (signIn == null || machine == null) {
                    LaunchedEffect(Unit) { leave() }
                } else {
                    SshTerminalScreen(app.sshShells, habits, SshShell(signIn), machine.name, onBack = { leave() })
                }
            }

            is Screen.AddMachine -> AddMachineScreen(
                hubs,
                app.newVersions,
                offered,
                onOfferedShown = { offered = null },
                onConnected = { connected(it, screen.again) },
                onSsh = { open(Screen.OverSsh(null)) },
                onBack = { leave() },
            )

            is Screen.OverSsh -> OverSshScreen(
                app.phone,
                habits,
                app.sshKeys,
                app.sshShells,
                signIn = screen.machine?.let(hubs::sshOf),
                go = machines.find { it.id == screen.machine }?.status is Status.HubStopped,
                onAdd = { connected(hubs.add(it.joined, it.name, it.ssh), screen.machine) },
                onImportKey = { open(Screen.Setting(SettingsPage.ImportKey)) },
                onBack = { leave() },
            )

            is Screen.Connected -> ConnectedScreen(hubs, machines, screen.machine, screen.other, onAnywhere = { open(Screen.Anywhere(screen.machine)) }, onDone = { leave() })

            Screen.Settings -> SettingsScreen(app.appearance, habits, app.notifier, app.sshKeys, hubs.yours, onPage = { open(Screen.Setting(it)) }, onBack = { leave() })

            is Screen.Setting -> SettingPage(
                app,
                machines,
                screen.page,
                onPage = { open(Screen.Setting(it)) },
                onDevice = { open(Screen.Device(it)) },
                onAddMachine = { open(Screen.AddMachine()) },
                onBack = { leave() },
            )

            is Screen.Device -> DeviceScreen(hubs, screen.id, onBack = { leave() })
        }
    }

    // One at a time. What was put away unanswered comes back only with a new number.
    val asks by hubs.asks.collectAsStateWithLifecycle()
    var putAway by remember { mutableStateOf(emptySet<Asks>()) }
    val now = asks.find { it !in putAway }
    if (now != null) {
        AsksSheet(
            now,
            machine = machines.find { it.id == now.machineId }?.name.orEmpty(),
            answer = { hubs.answerAsk(now, it) },
            onDismiss = { putAway = putAway.filter { it in asks }.toSet() + now },
        )
        return
    }
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    fun nameOf(hub: String) = machines.find { it.hub == hub }?.name
    val joining = yours.joining.firstOrNull()
    if (joining != null) {
        JoiningSheet(joining, nameOf(joining.machineId), onJoin = { hubs.yours.join(joining) }, onDecline = { hubs.yours.decline(joining) })
        return
    }
    val (hub, sharing) = yours.unasked ?: return
    SharingSheet(hubs, hub, nameOf(hub).orEmpty(), sharing, onDone = {})
}

@Composable
private fun SessionPart(app: MiniphantApp, machines: List<MachineState>, screen: Screen.SessionPart, onSubagent: (String) -> Unit, onBack: () -> Unit) {
    val hubs = app.hubs
    val session = rememberSession(hubs, machines.find { it.id == screen.key.machineId }, screen.key, onBack) ?: return
    when (screen.part) {
        Part.Screen -> TerminalScreen(
            hubs, app.habits, app.drafts, session.machine, session.key, session.current, session.name, session.agent, rememberCommands(), onBack,
        )
        Part.Execution -> ExecutionScreen(hubs, session, onSubagent, onBack)
        Part.Subagents -> SubagentsScreen(hubs, session, onSubagent, onBack)
        Part.Files -> FilesScreen(hubs, app.sent, session, onBack)
        Part.Changes -> ChangesScreen(hubs, app.sent, session, onBack)
    }
}

/** The terminal in which an agent is installed or signed in to. It leaves when that has ended. */
@Composable
private fun SetUpScreen(app: MiniphantApp, machines: List<MachineState>, key: SessionKey, onBack: () -> Unit) {
    val session = rememberSession(app.hubs, machines.find { it.id == key.machineId }, key, onBack) ?: return
    var began by rememberSaveable { mutableStateOf(false) }
    val runs = session.current != null
    LaunchedEffect(runs, session.machine.connected) {
        if (runs) began = true else if (began && session.machine.connected) onBack()
    }
    TerminalScreen(app.hubs, app.habits, app.drafts, session.machine, key, session.current, session.name, session.agent, rememberCommands(), onBack)
}

@Composable
private fun SettingPage(
    app: MiniphantApp,
    machines: List<MachineState>,
    page: SettingsPage,
    onPage: (SettingsPage) -> Unit,
    onDevice: (String) -> Unit,
    onAddMachine: () -> Unit,
    onBack: () -> Unit,
) {
    val habits = app.habits
    when (page) {
        SettingsPage.Look -> LookPage(app.appearance, onPage, onBack)
        SettingsPage.Colours -> ColoursPage(app.appearance, onBack)
        SettingsPage.Agents -> AgentsPage(habits, onPage, onBack)
        SettingsPage.Folder -> FolderPage(habits, onBack)
        SettingsPage.QuickPrompts -> QuickPromptsPage(habits, onBack)
        SettingsPage.Conversation -> ConversationPage(habits, onBack)
        SettingsPage.Terminal -> TerminalPage(habits, onPage, onBack)
        SettingsPage.Keys -> KeysPage(habits, onBack)
        SettingsPage.Notifications -> NotificationsPage(habits, app.notifier, machines, onBack)
        SettingsPage.Devices -> DevicesPage(app.hubs, onDevice, onAddMachine, onBack)
        SettingsPage.Security -> SecurityPage(habits, app.sshKeys, app.lock, onPage, onBack)
        SettingsPage.SshKeys -> SshKeysPage(app.sshKeys, app.hubs, machines, onPage, onBack)
        SettingsPage.ImportKey -> ImportKeyPage(app.sshKeys, onBack)
        SettingsPage.About -> AboutPage(app.newVersions, onPage, onBack)
        SettingsPage.Licences -> LicencesPage(onBack)
        SettingsPage.Log -> LogPage(app.log, onBack)
    }
}
