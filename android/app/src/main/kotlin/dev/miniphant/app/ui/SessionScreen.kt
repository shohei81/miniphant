package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlin.math.roundToInt
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.describeStatus
import dev.miniphant.app.kind
import dev.miniphant.app.name
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

private const val SCREEN_LINES = 200u
private const val REFRESH_MILLIS = 1000L

/**
 * A key herdr understands and the cap its button shows. Key caps are not
 * translated; [spoken] names the ones a screen reader cannot read out, and
 * [icon] draws the one whose name would not fit a narrow button.
 */
private class QuickKey(
    val key: String,
    val cap: String,
    @param:StringRes val spoken: Int? = null,
    @param:DrawableRes val icon: Int? = null,
)

private val enter = QuickKey("enter", "Enter", icon = R.drawable.ic_enter)
private val escape = QuickKey("esc", "Esc")
private val digits = listOf(QuickKey("1", "1"), QuickKey("2", "2"), QuickKey("3", "3"))

/** What answers most of an agent's questions; offered wherever a session waits. */
private val answers = listOf(enter) + digits + escape

/** Every key the app can press in a session. */
private val keys = listOf(
    enter,
    escape,
    QuickKey("tab", "Tab"),
    QuickKey("up", "↑", R.string.key_up),
    QuickKey("down", "↓", R.string.key_down),
) + digits + listOf(QuickKey("y", "y"), QuickKey("n", "n"))

/** One session on a screen of its own. */
@Composable
fun SessionScreen(
    hubs: HubRepository,
    machine: MachineState?,
    key: SessionKey,
    onBack: () -> Unit,
) {
    if (machine == null) {
        // The machine was removed, e.g. before a notification about it was tapped.
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val current = machine.sessions.find { it.id == key.sessionId }
    // Keeps the title in place after the session ends.
    val lastSeen = remember { Ref<Session>() }
    if (current != null) lastSeen.value = current
    val known = lastSeen.value
    val commands = rememberCommands()
    var menuOpen by remember { mutableStateOf(false) }
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)

    Page(
        top = {
            if (search.open) {
                val lines = SCREEN_LINES.toInt()
                SearchBar(search, pluralStringResource(R.plurals.search_lines, lines, lines))
            } else DetailBar(
                title = known?.name ?: machine.name,
                onBack = onBack,
                second = known?.let { "${it.agent} · ${machine.name}" },
            ) {
                Box {
                    IconAction(
                        R.drawable.ic_more,
                        stringResource(R.string.actions_for, known?.name ?: machine.name),
                        onClick = { menuOpen = true },
                    )
                    Menu(menuOpen, onDismiss = { menuOpen = false }) {
                        MenuItem(
                            stringResource(R.string.search),
                            onClick = {
                                menuOpen = false
                                search.show()
                            },
                        )
                        MenuLabel(stringResource(R.string.keys))
                        for (quick in keys) {
                            MenuItem(
                                quick.spoken?.let { stringResource(it) } ?: quick.cap,
                                onClick = {
                                    menuOpen = false
                                    commands.send { hubs.keys(key, listOf(quick.key)) }
                                },
                                enabled = current != null && machine.controllable,
                            )
                        }
                    }
                }
            }
        },
        commands = commands,
        // The whole page rather than its content, so that a refusal also stays above the keyboard.
        keyboard = true,
    ) { padding ->
        SessionPane(hubs, machine, key, commands, search, Modifier.fillMaxSize().padding(padding))
    }
}

/** What a session's terminal shows, kept current while it is on screen. */
class TerminalView(val text: String, val problem: String?)

@Composable
fun rememberTerminal(hubs: HubRepository, key: SessionKey, live: Boolean, lines: UInt): TerminalView {
    var text by remember(key) { mutableStateOf("") }
    var problem by remember(key) { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, live) {
        if (!live) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    text = hubs.read(key, lines).trimEnd()
                    problem = null
                } catch (e: HubException) {
                    problem = e.message
                }
                delay(REFRESH_MILLIS)
            }
        }
    }
    return TerminalView(text, problem)
}

/** The keys that answer an agent's question, as equal buttons in one row. */
@Composable
fun AnswerKeys(
    hubs: HubRepository,
    key: SessionKey,
    commands: Commands,
    enabled: Boolean,
    modifier: Modifier = Modifier,
) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        for (quick in answers) {
            PillButton(
                quick.cap,
                onClick = { commands.send { hubs.keys(key, listOf(quick.key)) } },
                Modifier.weight(1f),
                enabled = enabled,
                icon = quick.icon,
            )
        }
    }
}

/**
 * A session's terminal with a field to type to its agent and, while the
 * agent waits, the keys that answer it.
 */
@Composable
private fun SessionPane(
    hubs: HubRepository,
    machine: MachineState,
    key: SessionKey,
    commands: Commands,
    search: Search,
    modifier: Modifier = Modifier,
) {
    val session = machine.sessions.find { it.id == key.sessionId }
    val live = session != null
    val terminal = rememberTerminal(hubs, key, live, SCREEN_LINES)

    val trouble = when {
        machine.status !is Status.Connected -> machine.describeStatus(LocalResources.current)
        !live && machine.snapshot != null -> stringResource(R.string.session_ended)
        else -> terminal.problem
    }
    val usable = live && machine.controllable
    var prompt by rememberSaveable(key) { mutableStateOf("") }

    Column(modifier) {
        Line()
        Terminal(terminal.text, search, Modifier.weight(1f))
        if (trouble != null) {
            Problem(trouble, rail = Theme.space.x16)
        } else if (machine.readOnly) {
            ReadOnlyLine(rail = Theme.space.x16)
        }
        if (session?.kind == SessionStatus.Blocked) {
            AnswerKeys(
                hubs,
                key,
                commands,
                enabled = usable,
                Modifier.padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
            )
        }
        Composer(
            value = prompt,
            onValueChange = { prompt = it },
            placeholder = stringResource(R.string.prompt_hint, session?.agent ?: machine.name),
            onSend = {
                val text = prompt
                commands.send {
                    hubs.prompt(key, text)
                    // Only a delivered prompt leaves the field; a refused one stays to be sent again.
                    if (prompt == text) prompt = ""
                }
            },
            enabled = usable,
            maxLines = 4,
        )
    }
}

/**
 * Terminal text as text: in ink on the background, whatever colours the
 * terminal itself has. While [search] looks for something, its matches are
 * marked and the current one is scrolled into view.
 */
@Composable
private fun Terminal(text: String, search: Search, modifier: Modifier = Modifier) {
    val vertical = rememberScrollState()
    val horizontal = rememberScrollState()
    val query = search.looking
    val found = remember(text, query) { query?.let { occurrences(text, it) }.orEmpty() }
    SideEffect { search.total = found.size }
    val current = if (query == null) -1 else search.current

    // New output is followed only from the bottom, so reading further up is
    // not interrupted once a second; nor is a search.
    val searching by rememberUpdatedState(query != null)
    var followed by remember { mutableIntStateOf(0) }
    LaunchedEffect(vertical.maxValue) {
        if (!searching && vertical.value >= followed) vertical.scrollTo(vertical.maxValue)
        followed = vertical.maxValue
    }

    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val density = LocalDensity.current
    val start = found.getOrNull(current)
    LaunchedEffect(start, layout) {
        val shown = layout ?: return@LaunchedEffect
        if (start == null || start >= shown.layoutInput.text.length) return@LaunchedEffect
        val (top, side) = with(density) { Theme.space.x12.toPx() to Theme.space.x16.toPx() }
        // A third of the way in, so that what surrounds it shows as well.
        val line = shown.getLineTop(shown.getLineForOffset(start))
        vertical.scrollTo((line + top - vertical.viewportSize / 3f).roundToInt())
        horizontal.scrollTo((shown.getHorizontalPosition(start, true) + side - horizontal.viewportSize / 3f).roundToInt())
    }

    SelectionContainer(modifier.fillMaxWidth()) {
        Text(
            highlighted(AnnotatedString(text), query?.let { Highlight(it, current) }),
            Modifier
                .fillMaxSize()
                .verticalScroll(vertical)
                .horizontalScroll(horizontal)
                .padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
            style = Theme.type.terminal,
            softWrap = false,
            onTextLayout = { layout = it },
        )
    }
}
