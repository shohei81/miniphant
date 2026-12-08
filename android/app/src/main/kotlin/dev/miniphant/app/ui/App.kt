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
import dev.miniphant.app.HubRepository
import dev.miniphant.app.Notifier
import dev.miniphant.app.SessionKey
import dev.miniphant.app.Visible
import dev.miniphant.app.permissionsToRequestOnPairing

private sealed interface Screen {
    data object Sessions : Screen

    data class Session(val key: SessionKey) : Screen

    /** [replaces] is the machine being paired again, if any. */
    data class Pairing(val replaces: String?) : Screen

    data object Machines : Screen

    /** Also the screen's key for saved state. The session id comes last because it is the hub's to choose. */
    fun encode(): String =
        when (this) {
            Sessions -> "sessions"
            Machines -> "machines"
            is Pairing -> "pairing|${replaces.orEmpty()}"
            is Session -> "session|${key.machineId}|${key.sessionId}"
        }

    companion object {
        fun decode(text: String): Screen {
            val parts = text.split('|', limit = 3)
            return when (parts[0]) {
                "sessions" -> Sessions
                "machines" -> Machines
                "pairing" -> Pairing(parts[1].ifEmpty { null })
                else -> Session(SessionKey(parts[1], parts[2]))
            }
        }
    }
}

private val backStackSaver = listSaver<SnapshotStateList<Screen>, String>(
    save = { stack -> stack.map(Screen::encode) },
    restore = { saved -> saved.map(Screen::decode).toMutableStateList() },
)

/** The whole UI: a back stack of screens over the session list. */
@Composable
fun App(
    hubs: HubRepository,
    notifier: Notifier,
    requested: SessionKey?,
    onRequestShown: () -> Unit,
) {
    val backStack = rememberSaveable(saver = backStackSaver) { mutableStateListOf(Screen.Sessions) }
    val savedStates = rememberSaveableStateHolder()
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val screen = backStack.last()

    fun back(to: Int = backStack.lastIndex) {
        while (backStack.size > to) savedStates.removeState(backStack.removeAt(backStack.lastIndex).encode())
    }
    BackHandler(enabled = backStack.size > 1) { back() }

    LaunchedEffect(requested) {
        if (requested != null) {
            back(to = 1)
            backStack += Screen.Session(requested)
            onRequestShown()
        }
    }

    LifecycleResumeEffect(screen) {
        notifier.setVisible(
            when (screen) {
                Screen.Sessions -> Visible.Inbox
                is Screen.Session -> Visible.Detail(screen.key)
                else -> null
            },
        )
        onPauseOrDispose { notifier.setVisible(null) }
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
            Screen.Sessions -> SessionsScreen(
                machines = machines,
                onOpen = { backStack += Screen.Session(it) },
                onPair = { replaces -> backStack += Screen.Pairing(replaces) },
                onMachines = { backStack += Screen.Machines },
            )

            is Screen.Session -> SessionScreen(
                hubs = hubs,
                machine = machines.find { it.id == screen.key.machineId },
                key = screen.key,
                onBack = ::back,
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
                onBack = ::back,
            )

            Screen.Machines -> MachinesScreen(
                machines = machines,
                onRename = hubs::rename,
                onRemove = hubs::remove,
                onPair = { replaces -> backStack += Screen.Pairing(replaces) },
                onBack = ::back,
            )
        }
    }
}
