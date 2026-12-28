package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.News
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.age
import dev.miniphant.app.SshSignIn
import dev.miniphant.app.describeStatus
import dev.miniphant.app.folderName
import dev.miniphant.app.listed
import dev.miniphant.app.reached
import dev.miniphant.app.reconnects
import dev.miniphant.app.shortPath
import dev.miniphant.app.state
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.NewSession
import uniffi.mphant_ffi.StartOptions
import uniffi.mphant_ffi.Status

/** How many of the folders used last a machine's page lists. */
private const val FOLDERS_SHOWN = 5

/** Where the rows of a machine's page lead. */
class MachineWays(
    val opened: (SessionKey) -> Unit,
    val newSession: (folder: String) -> Unit,
    /** To add the machine anew in place of this one; over SSH when it is reached that way. */
    val connectAgain: () -> Unit,
    /** To the user's own computer, from the demo. */
    val addMachine: () -> Unit,
    /** The shell over SSH, for which no hub is needed. */
    val sshShell: () -> Unit,
    val diagnostics: () -> Unit,
    /** How to reach the machine away from home. */
    val anywhere: () -> Unit,
    val back: () -> Unit,
)

/** One machine: what is wrong with it, how it is reached, a shell on it, the folders used last, and what this phone keeps of it. */
@Composable
fun MachineScreen(hubs: HubRepository, machine: MachineState?, ways: MachineWays) {
    if (machine == null) {
        LaunchedEffect(Unit) { ways.back() }
        return
    }
    val commands = rememberCommands()
    var renaming by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf(false) }
    var removingAll by rememberSaveable { mutableStateOf(false) }
    var sharing by rememberSaveable { mutableStateOf(false) }
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    val shared = yours.isShared(machine.hub)
    val to = yours.sharing[machine.hub]
    var checking by rememberSaveable { mutableStateOf(false) }
    var answered by remember(machine.id) { mutableLongStateOf(-1L) }

    var options by remember(machine.id) { mutableStateOf<StartOptions?>(null) }
    LaunchedEffect(machine.id, machine.controllable) {
        if (!machine.controllable) return@LaunchedEffect
        try {
            options = hubs.startOptions(machine.id)
        } catch (_: HubException) {
            // The page does without its folders.
        }
    }

    val reached = machine.reached(LocalResources.current)
    Page(top = { DetailBar(machine.name, ways.back, second = machine.state(LocalResources.current)) }, commands = commands) { padding ->
        Form(padding) {
            Trouble(machine, yours.shutOut(machine.hub), ways)
            if (machine.demo) DemoCard(ways.addMachine)
            SettingsGroup(label = null) {
                if (!machine.demo) {
                    row {
                        SettingsRow(
                            stringResource(R.string.check_connection),
                            icon = R.drawable.ic_activity,
                            second = if (answered >= 0) stringResource(R.string.check_answered, answered) else null,
                            enabled = machine.on && !machine.pairAgain,
                            onClick = { checking = true },
                        )
                    }
                    row { SettingsRow(stringResource(R.string.diagnostics), icon = R.drawable.ic_info, onClick = ways.diagnostics) }
                }
                if (reached != null) row { ReachedRow(machine, reached, hubs.sshOf(machine.id), ways.connectAgain) }
                if (machine.on && machine.ssh == null && !machine.demo) {
                    row {
                        SettingsRow(
                            stringResource(R.string.anywhere_title, machine.name),
                            icon = R.drawable.ic_globe,
                            onClick = ways.anywhere,
                        )
                    }
                }
                row {
                    SettingsRow(
                        stringResource(R.string.machine_shell),
                        icon = R.drawable.ic_square_terminal,
                        enabled = (machine.controllable || machine.on && machine.ssh != null) && !commands.busy,
                        onClick = {
                            if (!machine.controllable) return@SettingsRow ways.sshShell()
                            commands.send {
                                val shell = hubs.newSession(machine.id, NewSession("~"))
                                ways.opened(SessionKey(machine.id, shell))
                            }
                        },
                    )
                }
            }
            val known = options
            val recent = known?.folders.orEmpty().filter { it.usedAt != null }.take(FOLDERS_SHOWN)
            if (known != null && recent.isNotEmpty()) {
                SettingsGroup(stringResource(R.string.recent_folders)) {
                    for (folder in recent) {
                        row {
                            FolderCell(folder.path, known.home, folder.usedAt, folder.repo || isRepo(machine, folder.path), { ways.newSession(folder.path) }) {
                                EndIcon(R.drawable.ic_plus)
                            }
                        }
                    }
                }
            }
            SettingsGroup(stringResource(R.string.this_machine), footer = if (machine.demo) null else stringResource(if (shared) R.string.remove_hint_shared else R.string.remove_hint)) {
                row { SettingsRow(stringResource(R.string.rename), icon = R.drawable.ic_pencil, onClick = { renaming = true }) {} }
                if (to != null) {
                    row {
                        SettingsRow(
                            stringResource(R.string.share_machine),
                            icon = R.drawable.ic_monitor_smartphone,
                            second = LocalResources.current.listed(to.others.map { it.name }),
                            onClick = { sharing = true },
                        ) {}
                    }
                }
                row { SettingsRow(stringResource(R.string.remove_machine), icon = R.drawable.ic_trash_2, danger = true, onClick = { removing = true }) }
                if (shared) {
                    row {
                        SettingsRow(stringResource(R.string.remove_machine_everywhere), icon = R.drawable.ic_trash_2, danger = true, onClick = { removingAll = true })
                    }
                }
            }
        }
    }

    if (checking) {
        CheckSheet(machine, hubs, onAnswered = { answered = it }, onConnectAgain = ways.connectAgain, onAnywhere = ways.anywhere, onDismiss = { checking = false })
    }
    if (renaming) {
        RenameDialog(
            machine,
            onRename = {
                hubs.rename(machine.id, it)
                renaming = false
            },
            onDismiss = { renaming = false },
        )
    }
    if (removing) {
        ConfirmDialog(
            title = stringResource(R.string.remove_title, machine.name),
            text = stringResource(
                when {
                    machine.demo -> R.string.remove_demo_body
                    shared -> R.string.remove_machine_body_shared
                    else -> R.string.remove_machine_body
                },
            ),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                hubs.remove(machine.id)
                ways.back()
            },
            onDismiss = { removing = false },
        )
    }
    if (removingAll) {
        ConfirmDialog(
            title = stringResource(R.string.remove_machine_everywhere_title, machine.name),
            text = stringResource(R.string.remove_machine_everywhere_body),
            confirm = stringResource(R.string.remove_everywhere_confirm),
            onConfirm = {
                removingAll = false
                // The page leaves once the machine is gone.
                machine.hub?.let(hubs.yours::removeMachine)
            },
            onDismiss = { removingAll = false },
        )
    }
    if (sharing && to != null && machine.hub != null) {
        SharingSheet(hubs, machine.hub, machine.name, to, onDone = { sharing = false })
    }
}

/** How the machine is reached now; over SSH, how it is signed in to, which can be changed. */
@Composable
private fun ReachedRow(machine: MachineState, reached: String, ssh: SshSignIn?, onSsh: () -> Unit) {
    SettingsRow(
        stringResource(R.string.reached_how),
        icon = R.drawable.ic_waypoints,
        value = reached,
        second = ssh?.let { stringResource(R.string.ssh_where, it.user, it.host, it.port) },
        onClick = if (ssh != null) onSsh else null,
    )
}

/** What keeps the machine from being used, in a sentence, and the button that helps where one does. */
@Composable
private fun Trouble(machine: MachineState, shutOut: News.ShutOut?, ways: MachineWays) {
    val status = machine.status
    if (!machine.on || (status is Status.Connecting && !machine.pairAgain)) return
    if (status is Status.Connected && !machine.readOnly) return
    if (shutOut == null && machine.silence != null && rememberSilent(machine)) return AwayCard(machine, ways.anywhere)
    Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
        val resources = LocalResources.current
        when {
            status is Status.Connected -> FormText(stringResource(R.string.read_only))
            machine.reconnects && shutOut == null -> Loading(machine.describeStatus(resources))
            else -> FormText(shutOut?.let(resources::shutOut) ?: machine.describeStatus(resources), problem = true)
        }
        when {
            status is Status.Connected -> PillButton(stringResource(R.string.connect_again), ways.connectAgain, small = true)
            status is Status.Outdated -> InstallLine()
            status is Status.HubStopped -> PillButton(stringResource(R.string.start_hub), ways.connectAgain, kind = ButtonKind.Primary, small = true)
            // Not for a certificate that changed: that needs a look at the machine first.
            machine.pairAgain || status is Status.Rejected || status is Status.HostKeyChanged || status is Status.SignInRefused ->
                PillButton(stringResource(R.string.connect_again), ways.connectAgain, kind = ButtonKind.Primary, small = true)
        }
    }
}

/** Whether a session of the machine in [path] said that it is a repository. */
fun isRepo(machine: MachineState, path: String): Boolean = machine.sessions.any { it.cwd == path && it.repo != null }

/** A folder of a machine as a row of a card: its name, where it is, and when it was used. */
@Composable
fun FolderCell(path: String, home: String, usedAt: ULong?, repo: Boolean, onClick: () -> Unit, end: @Composable () -> Unit) {
    val short = shortPath(path, home)
    val parent = short.substringBeforeLast('/', "").ifEmpty { "/" }.takeIf { short != "~" && short != "/" }
    val age = usedAt?.let { LocalResources.current.age(System.currentTimeMillis() / 1000 - it.toLong()) }
    SettingsRow(
        folderName(short),
        icon = if (repo) R.drawable.ic_folder_git_2 else R.drawable.ic_folder,
        second = listOfNotNull(parent, age).joinToString(" · ").ifEmpty { null },
        secondLines = 1,
        onClick = onClick,
        control = end,
    )
}

@Composable
private fun RenameDialog(machine: MachineState, onRename: (String?) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(machine.localName.orEmpty()) }
    Sheet(
        title = stringResource(R.string.rename_title),
        onDismiss = onDismiss,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.save),
                onClick = { onRename(name.trim().ifEmpty { null }) },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
        },
    ) {
        Field(
            value = name,
            onValueChange = { name = it },
            label = stringResource(R.string.machine_name),
            hint = stringResource(R.string.rename_hint),
            placeholder = machine.hubName,
        )
    }
}
