package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Drafts
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SshShell
import dev.miniphant.app.SshShells
import dev.miniphant.app.USUAL_TERMINAL_TEXT
import dev.miniphant.app.explain
import dev.miniphant.app.runs
import dev.miniphant.app.terminal.Terminal
import dev.miniphant.app.terminal.TerminalView
import dev.miniphant.app.terminalPoints
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SshException

/** [key]'s terminal while the app is in front, in the colours of the app; null while there is none. */
@Composable
fun rememberTerminal(hubs: HubRepository, key: SessionKey, live: Boolean): Terminal? {
    val colors = Theme.colors.terminal
    var terminal by remember(key) { mutableStateOf<Terminal?>(null) }
    LifecycleStartEffect(key, colors, live) {
        val shown = if (live) Terminal(hubs, key, colors) else null
        terminal = shown
        onStopOrDispose {
            shown?.close()
            terminal = null
        }
    }
    return terminal
}

/** A session's terminal, over the whole screen. A shell's is all there is of it, so [menu] offers the rest there. */
@Composable
fun TerminalScreen(
    hubs: HubRepository,
    habits: Habits,
    drafts: Drafts,
    machine: MachineState,
    key: SessionKey,
    session: Session?,
    name: String,
    agent: String?,
    commands: Commands,
    onBack: () -> Unit,
    /** What can be done once the session has ended. */
    again: Pair<String, () -> Unit>? = null,
    menu: (@Composable () -> Unit)? = null,
) {
    val terminal = rememberTerminal(hubs, key, live = session != null)
    val resources = LocalResources.current
    val state = terminal?.state
    val title = session?.title?.takeIf { agent == null && it.isNotBlank() }
    val what = title ?: session?.runs(resources) ?: machine.name
    val crowded = rememberCrowded()
    Page(
        top = { if (!crowded) TerminalBar(name, agent, listOfNotNull(what, state?.let { "${it.cols} × ${it.rows}" }).joinToString(" · "), terminal, habits, onBack, menu) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        val away = machine.takeUnless { it.connected }
        val trouble = if (session == null && machine.snapshot != null) stringResource(R.string.session_ended) else null
        when {
            terminal != null -> TerminalPane(
                terminal,
                habits,
                TerminalFiles(drafts, machine.id),
                writable = session != null && machine.controllable,
                commands,
                modifier,
                away,
                trouble,
            )
            away != null -> Box(modifier) { Away(away) }
            trouble != null -> Column(modifier) { Ended(trouble, again) }
        }
    }
}

/** That a session is over, and the way to go on where there is one. */
@Composable
fun Ended(text: String, again: Pair<String, () -> Unit>?) {
    Note(text)
    if (again == null) return
    PillButton(
        again.first,
        again.second,
        Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12),
        kind = ButtonKind.Primary,
        small = true,
    )
}

/** The [shell] on a machine reached over SSH, without a hub: the one that runs there already, or a new one. It ends with its connection. */
@Composable
fun SshTerminalScreen(shells: SshShells, habits: Habits, shell: SshShell, name: String, onBack: () -> Unit) {
    val signIn = shell.signIn
    val context = LocalContext.current
    val resources = LocalResources.current
    val colors = Theme.colors.terminal
    val commands = rememberCommands()
    val terminal = shells[shell]
    var problem by remember { mutableStateOf<String?>(null) }
    var round by remember { mutableIntStateOf(0) }
    val state = terminal?.state
    val crowded = rememberCrowded()
    Page(
        top = { if (!crowded) TerminalBar(name, null, listOfNotNull(signIn.address, state?.let { "${it.cols} × ${it.rows}" }).joinToString(" · "), terminal, habits, onBack) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        BoxWithConstraints(Modifier.fillMaxSize().padding(padding)) {
            val size = with(LocalDensity.current) { TerminalView.sizeIn(context, maxWidth.roundToPx(), maxHeight.roundToPx(), null) }
            LaunchedEffect(round) {
                problem = null
                try {
                    shells.open(shell, size, colors)
                } catch (e: SshException) {
                    problem = e.explain(resources, signIn.host, signIn.key != null)
                }
            }
            val again = stringResource(R.string.terminal_open_again) to { round++; Unit }
            when {
                terminal != null -> {
                    val ended = terminal.detached
                    TerminalPane(
                        terminal,
                        habits,
                        files = null,
                        writable = ended == null,
                        commands,
                        Modifier.fillMaxSize(),
                        trouble = ended?.ifEmpty { stringResource(R.string.terminal_ended) },
                        again = again.takeIf { ended != null },
                    )
                }
                problem != null -> EmptyState(problem.orEmpty()) { PillButton(again.first, again.second) }
                else -> Loading(stringResource(R.string.ssh_step_connecting, signIn.host))
            }
        }
    }
}

/** What stands over a terminal: its name, what runs in it at which size, and the capsule for its text and for copying. */
@Composable
private fun TerminalBar(
    name: String,
    agent: String?,
    second: String,
    terminal: Terminal?,
    habits: Habits,
    onBack: () -> Unit,
    menu: (@Composable () -> Unit)? = null,
) {
    val context = LocalContext.current
    DetailBar(name, onBack, second = second, mark = { AgentMark(agent, tint = Theme.colors.ink) }) {
        SizeMenu(habits, sized = terminal?.hubKnows != false)
        CopyAction(stringResource(R.string.terminal_copy), large = true) { terminal?.let { context.copy(name, it.shown()) } }
        menu?.invoke()
    }
}

/** The size of a terminal and of its text. Only one a hub keeps has another size [sized] on the desktop. */
@Composable
private fun SizeMenu(habits: Habits, sized: Boolean) {
    var open by remember { mutableStateOf(false) }
    val habit by habits.fits.flow.collectAsStateWithLifecycle()
    val fits = habit || !sized
    val points by habits.terminalText.flow.collectAsStateWithLifecycle()
    Box {
        IconAction(R.drawable.ic_a_large_small, stringResource(R.string.terminal_size), onClick = { open = true })
        Menu(open, onDismiss = { open = false }) {
            if (sized) {
                for (fit in listOf(true, false)) {
                    MenuItem(
                        stringResource(if (fit) R.string.terminal_fit else R.string.terminal_desktop_size),
                        onClick = {
                            open = false
                            habits.fits.value = fit
                        },
                        icon = if (fit) R.drawable.ic_smartphone else R.drawable.ic_laptop,
                        chosen = fits == fit,
                    )
                }
                Line(Modifier.padding(horizontal = Theme.space.x18, vertical = Theme.space.x6))
            }
            // These stay open: the size is found by trying.
            MenuItem(
                stringResource(R.string.terminal_text_larger),
                onClick = { habits.terminalText.value = (points + 1).coerceIn(terminalPoints) },
                enabled = fits && points < terminalPoints.endInclusive,
                icon = R.drawable.ic_circle_plus,
            )
            MenuItem(
                stringResource(R.string.terminal_text_smaller),
                onClick = { habits.terminalText.value = (points - 1).coerceIn(terminalPoints) },
                enabled = fits && points > terminalPoints.start,
                icon = R.drawable.ic_circle_minus,
            )
            MenuItem(
                stringResource(R.string.terminal_text_reset),
                onClick = { habits.terminalText.value = USUAL_TERMINAL_TEXT },
                enabled = fits && points != USUAL_TERMINAL_TEXT,
                icon = R.drawable.ic_rotate_ccw,
            )
        }
    }
}
