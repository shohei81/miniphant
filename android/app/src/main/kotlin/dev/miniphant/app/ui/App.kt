package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Appearance
import dev.miniphant.app.Archives
import dev.miniphant.app.SignIns
import dev.miniphant.app.BotKey
import dev.miniphant.app.Destination
import dev.miniphant.app.HubRepository
import dev.miniphant.app.Notifier
import dev.miniphant.app.SessionKey
import dev.miniphant.app.Visible
import dev.miniphant.app.call.Calls
import dev.miniphant.app.permissionsToRequestOnPairing

private sealed interface Screen {
    data object Home : Screen

    /** What waits for the user: agents with a question, and approvals. */
    data object Inbox : Screen

    data class Session(val key: SessionKey) : Screen

    /** A session's terminal, files and changes; on its changes with [diff]. */
    data class Pane(val key: SessionKey, val diff: Boolean = false) : Screen

    data class Bot(val key: BotKey) : Screen

    /** The voice call with a bot; it lies over the bot's chat. */
    data class Call(val bot: BotKey) : Screen

    /** [bot] is the bot being edited; null defines a new one. */
    data class BotForm(val machineId: String, val bot: String?) : Screen

    data class NewRoutine(val bot: BotKey) : Screen

    /** A new bot from a role; Blank leads on to [BotForm]. */
    data class NewBot(val machineId: String) : Screen

    /** A new session in herdr on the machine. */
    data class NewSession(val machineId: String) : Screen

    /** What the bot knows, does by itself and may touch. */
    data class BotPage(val bot: BotKey) : Screen

    /** The bot's browser, live; with [takeOver] it is taken over as the screen opens. */
    data class Browser(val bot: BotKey, val takeOver: Boolean) : Screen

    /** [replaces] is the machine being paired again, if any. */
    data class Pairing(val replaces: String?) : Screen

    data object Settings : Screen

    data class Voice(val machineId: String) : Screen

    /** What [bot] remembers; without a bot, what the machine's bots are told about the user. */
    data class Notes(val machineId: String, val bot: String?) : Screen

    data class Connectors(val machineId: String) : Screen

    data class Connector(val machineId: String, val name: String) : Screen

    /** Also the screen's key for saved state. The session id comes last because it is the hub's to choose. */
    fun encode(): String =
        when (this) {
            Home -> "home"
            Inbox -> "inbox"
            Settings -> "settings"
            is Pairing -> "pairing|${replaces.orEmpty()}"
            is BotForm -> "bot-form|$machineId|${bot.orEmpty()}"
            is Bot -> "bot|${key.machineId}|${key.name}"
            is Call -> "call|${bot.machineId}|${bot.name}"
            is Voice -> "voice|$machineId"
            is Notes -> "notes|$machineId|${bot.orEmpty()}"
            is Connectors -> "connectors|$machineId"
            is Connector -> "connector|$machineId|$name"
            is NewRoutine -> "new-routine|${bot.machineId}|${bot.name}"
            is NewBot -> "new-bot|$machineId"
            is NewSession -> "new-session|$machineId"
            is BotPage -> "bot-page|${bot.machineId}|${bot.name}"
            is Browser -> "${if (takeOver) "browser-take" else "browser"}|${bot.machineId}|${bot.name}"
            is Session -> "session|${key.machineId}|${key.sessionId}"
            is Pane -> "${if (diff) "pane-diff" else "pane"}|${key.machineId}|${key.sessionId}"
        }

    companion object {
        fun decode(text: String): Screen {
            val parts = text.split('|', limit = 3)
            return when (parts[0]) {
                "home" -> Home
                "inbox" -> Inbox
                "settings" -> Settings
                "pairing" -> Pairing(parts[1].ifEmpty { null })
                "bot-form" -> BotForm(parts[1], parts[2].ifEmpty { null })
                "bot" -> Bot(BotKey(parts[1], parts[2]))
                "call" -> Call(BotKey(parts[1], parts[2]))
                "voice" -> Voice(parts[1])
                "notes" -> Notes(parts[1], parts[2].ifEmpty { null })
                "connectors" -> Connectors(parts[1])
                "connector" -> Connector(parts[1], parts[2])
                "new-routine" -> NewRoutine(BotKey(parts[1], parts[2]))
                "new-bot" -> NewBot(parts[1])
                "new-session" -> NewSession(parts[1])
                "bot-page" -> BotPage(BotKey(parts[1], parts[2]))
                "browser" -> Browser(BotKey(parts[1], parts[2]), takeOver = false)
                "browser-take" -> Browser(BotKey(parts[1], parts[2]), takeOver = true)
                "pane" -> Pane(SessionKey(parts[1], parts[2]))
                "pane-diff" -> Pane(SessionKey(parts[1], parts[2]), diff = true)
                else -> Session(SessionKey(parts[1], parts[2]))
            }
        }
    }
}

private val backStackSaver = listSaver<SnapshotStateList<Screen>, String>(
    save = { stack -> stack.map(Screen::encode) },
    restore = { saved -> rooted(saved.map(Screen::decode), Screen.Home).toMutableStateList() },
)

/** The whole UI: a back stack of screens over the home destinations. */
@Composable
fun App(
    hubs: HubRepository,
    calls: Calls,
    archives: Archives,
    signIns: SignIns,
    notifier: Notifier,
    appearance: Appearance,
    requested: Destination?,
    onRequestShown: () -> Unit,
) {
    val backStack = rememberSaveable(saver = backStackSaver) { mutableStateListOf<Screen>(Screen.Home) }
    var tab by rememberSaveable { mutableStateOf(HomeTab.Sessions) }
    val savedStates = rememberSaveableStateHolder()
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val showsUsage by appearance.showsUsage.collectAsStateWithLifecycle()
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
    BackHandler(enabled = backStack.size > 1) { leave() }

    LaunchedEffect(requested) {
        if (requested != null) {
            back(to = 1)
            when (requested) {
                Destination.Inbox -> backStack += Screen.Inbox
                is Destination.Session -> backStack += Screen.Session(requested.key)
                is Destination.Chat -> backStack += Screen.Bot(requested.bot)
                is Destination.Call -> {
                    backStack += Screen.Bot(requested.bot)
                    backStack += Screen.Call(requested.bot)
                }
            }
            onRequestShown()
        }
    }

    LifecycleResumeEffect(screen, tab) {
        notifier.setVisible(
            when (screen) {
                Screen.Home -> when (tab) {
                    HomeTab.Sessions -> Visible.Sessions
                    HomeTab.Bots -> null
                }
                Screen.Inbox -> Visible.Inbox
                is Screen.Session -> Visible.Detail(screen.key)
                is Screen.Bot -> Visible.Chat(screen.key)
                // The call shows the bot's replies and approvals as its chat does.
                is Screen.Call -> Visible.Chat(screen.bot)
                else -> null
            },
        )
        onPauseOrDispose { notifier.setVisible(null) }
    }
    LifecycleResumeEffect(Unit) {
        notifier.inFront = true
        onPauseOrDispose { notifier.inFront = false }
    }

    val context = LocalContext.current
    // A pairing waiting for the permission prompts to close. Like every copy
    // of a link it stays out of saved state.
    var pendingPairing by remember { mutableStateOf<(() -> Unit)?>(null) }
    val askForPermissions =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            pendingPairing?.invoke()
            pendingPairing = null
        }

    savedStates.SaveableStateProvider(screen.encode()) {
        when (screen) {
            Screen.Home -> HomeScreen(
                hubs = hubs,
                calls = calls,
                machines = machines,
                showsUsage = showsUsage,
                tab = tab,
                onTab = { tab = it },
                onOpenSession = { backStack += Screen.Session(it) },
                onOpenPane = { key, diff -> backStack += Screen.Pane(key, diff) },
                onOpenBot = { backStack += Screen.Bot(it) },
                onOpenBrowser = { backStack += Screen.Browser(it, takeOver = false) },
                onNewBot = { backStack += Screen.NewBot(it) },
                onNewSession = { backStack += Screen.NewSession(it) },
                onPair = { replaces -> backStack += Screen.Pairing(replaces) },
                onOpenInbox = { backStack += Screen.Inbox },
                onSettings = { backStack += Screen.Settings },
            )

            Screen.Inbox -> InboxTab(
                hubs = hubs,
                machines = machines,
                onOpenSession = { backStack += Screen.Session(it) },
                onOpenPane = { key, diff -> backStack += Screen.Pane(key, diff) },
                onOpenBot = { backStack += Screen.Bot(it) },
                onOpenBrowser = { backStack += Screen.Browser(it, takeOver = false) },
                onBack = ::leave,
            )

            is Screen.Session -> SessionScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.key.machineId },
                key = screen.key,
                onBack = ::leave,
                onNewSession = { backStack += Screen.NewSession(it) },
                onPane = { backStack += Screen.Pane(screen.key) },
            )

            is Screen.Pane -> PaneScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.key.machineId },
                key = screen.key,
                startsOnDiff = screen.diff,
                onBack = ::leave,
            )

            is Screen.Bot -> BotScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.key.machineId },
                name = screen.key.name,
                onPage = { backStack += Screen.BotPage(screen.key) },
                onEdit = { backStack += Screen.BotForm(screen.key.machineId, screen.key.name) },
                onBrowser = { backStack += Screen.Browser(screen.key, takeOver = false) },
                onCall = { backStack += Screen.Call(screen.key) },
                onVoice = { backStack += Screen.Voice(screen.key.machineId) },
                onBack = ::leave,
            )

            is Screen.BotPage -> BotPageScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.bot.machineId },
                name = screen.bot.name,
                onAboutYou = { backStack += Screen.Notes(screen.bot.machineId, bot = null) },
                onMemory = { backStack += Screen.Notes(screen.bot.machineId, screen.bot.name) },
                onAddRoutine = { backStack += Screen.NewRoutine(screen.bot) },
                onConnector = { backStack += Screen.Connector(screen.bot.machineId, it) },
                onConnectors = { backStack += Screen.Connectors(screen.bot.machineId) },
                onEdit = { backStack += Screen.BotForm(screen.bot.machineId, screen.bot.name) },
                onExport = { title -> archives.export(screen.bot, title) },
                onBrowser = { takeOver -> backStack += Screen.Browser(screen.bot, takeOver) },
                onBack = ::leave,
            )

            is Screen.NewSession -> NewSessionScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                onOpened = { session ->
                    if (leave() && session != null) backStack += Screen.Session(session)
                },
                onBack = ::leave,
            )

            is Screen.NewBot -> NewBotScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                onImport = { machineId, archive ->
                    archives.import(machineId, archive, machines.find { it.id == machineId }?.name.orEmpty())
                },
                onCreated = { bot ->
                    if (leave()) backStack += Screen.Bot(bot)
                },
                onBack = ::leave,
            )

            is Screen.Call -> CallScreen(
                hubs = hubs,
                calls = calls,
                machine = machines.find { it.id == screen.bot.machineId },
                name = screen.bot.name,
                onEdit = { backStack += Screen.BotForm(screen.bot.machineId, screen.bot.name) },
                onVoice = { backStack += Screen.Voice(screen.bot.machineId) },
                onBack = ::leave,
            )

            is Screen.BotForm -> BotFormScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                editing = screen.bot,
                onDone = ::leave,
                onBack = ::leave,
            )

            is Screen.NewRoutine -> NewRoutineScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.bot.machineId },
                bot = screen.bot.name,
                onDone = ::leave,
                onBack = ::leave,
            )

            is Screen.Pairing -> PairingScreen(
                machines = machines,
                replaces = machines.find { it.id == screen.replaces },
                onPair = { link, name ->
                    val pair = {
                        hubs.pair(link, name, screen.replaces)
                        back(to = 1)
                    }
                    // Asked before connecting, so that the first attempt
                    // already has access to the local network.
                    val permissions = context.permissionsToRequestOnPairing()
                    if (permissions.isEmpty()) {
                        pair()
                    } else {
                        pendingPairing = pair
                        askForPermissions.launch(permissions)
                    }
                },
                onBack = ::leave,
            )

            Screen.Settings -> SettingsScreen(
                machines = machines,
                appearance = appearance,
                notifier = notifier,
                onRename = hubs::rename,
                onRemove = hubs::remove,
                onRelay = hubs::setRelay,
                onCheck = hubs::checkConnection,
                onPair = { replaces -> backStack += Screen.Pairing(replaces) },
                onVoice = { backStack += Screen.Voice(it) },
                onBack = ::leave,
            )

            is Screen.Voice -> VoiceScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                onBack = ::leave,
            )

            is Screen.Connectors -> ConnectorsScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                onOpen = { backStack += Screen.Connector(screen.machineId, it) },
                onBack = ::leave,
            )

            is Screen.Connector -> ConnectorScreen(
                hubs = hubs,
                signIns = signIns,
                machine = machines.find { it.id == screen.machineId },
                name = screen.name,
                onBack = ::leave,
            )

            is Screen.Browser -> BrowserScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.bot.machineId },
                name = screen.bot.name,
                takeOver = screen.takeOver,
                onBack = ::leave,
            )

            is Screen.Notes -> NotesScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.machineId },
                bot = screen.bot,
                onBack = ::leave,
            )
        }
    }
    SignInSheet(signIns)
    ArchiveSheets(archives, machines, onOpenBot = { bot ->
        back(to = 1)
        backStack += Screen.Bot(bot)
    })
}
