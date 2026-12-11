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
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlin.math.roundToInt
import dev.miniphant.app.Appearance
import dev.miniphant.app.CHAT_LIMIT
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionView
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.describeStatus
import dev.miniphant.app.kind
import dev.miniphant.app.name
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.effortCommand
import uniffi.mphant_ffi.modelCommand
import uniffi.mphant_ffi.turnChoices
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

private const val SCREEN_LINES = 200u
private const val REFRESH_MILLIS = 1000L

/** How much of the terminal is read while an agent waits in the chat, and how much of it is shown. */
private const val QUESTION_LINES = 40u
private const val QUESTION_SHOWN = 10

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
    appearance: Appearance,
    machine: MachineState?,
    key: SessionKey,
    onBack: () -> Unit,
    onNewSession: (machineId: String) -> Unit,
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
    // What the settings say sessions open in; the other view stays one tap away.
    var chosen by rememberSaveable { mutableStateOf<SessionView?>(null) }
    val opening by appearance.sessionView.collectAsStateWithLifecycle()
    val chat = known?.chat == true
    val view = SessionView.shown(chosen, opening, chat)
    val loaded = hubs.sessionChats.collectAsStateWithLifecycle().value[key].orEmpty().size
    // One draft for both views, so switching between them keeps what was typed.
    var prompt by rememberSaveable(key) { mutableStateOf("") }

    Page(
        top = {
            Column {
                if (search.open) {
                    SearchBar(
                        search,
                        when {
                            view == SessionView.Terminal -> {
                                val lines = SCREEN_LINES.toInt()
                                pluralStringResource(R.plurals.search_lines, lines, lines)
                            }
                            loaded < CHAT_LIMIT -> stringResource(R.string.search_conversation)
                            else -> pluralStringResource(R.plurals.search_messages, CHAT_LIMIT, CHAT_LIMIT)
                        },
                    )
                } else DetailBar(
                    title = known?.name ?: machine.name,
                    onBack = onBack,
                    second = known?.let { listOfNotNull(it.agent, place(it), machine.name).joinToString(" · ") },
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
                            MenuItem(
                                stringResource(R.string.open_herdr_pane),
                                onClick = {
                                    menuOpen = false
                                    commands.send { hubs.openPane(key) }
                                },
                                enabled = current != null && machine.controllable,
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
                if (chat) {
                    Tabs(
                        SessionView.entries,
                        selected = view,
                        onSelect = {
                            chosen = it
                            // What is searched is what is shown; a search in the other one is over.
                            search.close()
                        },
                        Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8),
                    ) { stringResource(it.label) }
                }
            }
        },
        commands = commands,
        // The whole page rather than its content, so that a refusal also stays above the keyboard.
        keyboard = true,
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when (view) {
            SessionView.Chat -> SessionChatPane(
                hubs, machine, key, commands, search, prompt, { prompt = it }, { onNewSession(machine.id) }, modifier,
            )
            SessionView.Terminal -> SessionPane(hubs, machine, key, commands, search, prompt, { prompt = it }, modifier)
        }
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
 * A session's conversation as its harness wrote it down, with a field to
 * type to its agent. While the agent waits, the open step stands at the end
 * with what the terminal shows and the keys that answer it; while it works,
 * the button in the field interrupts it.
 */
@Composable
private fun SessionChatPane(
    hubs: HubRepository,
    machine: MachineState,
    key: SessionKey,
    commands: Commands,
    search: Search,
    prompt: String,
    onPrompt: (String) -> Unit,
    onNewSession: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val session = machine.sessions.find { it.id == key.sessionId }
    val live = session != null
    val connected = machine.status is Status.Connected
    val chats by hubs.sessionChats.collectAsStateWithLifecycle()
    val messages = chats[key]
    var failed by remember(key) { mutableStateOf<String?>(null) }

    DisposableEffect(key) {
        hubs.watchSession(key)
        onDispose { hubs.unwatchSession(key) }
    }
    // The hub follows a session for one connection, so every new one asks again.
    LaunchedEffect(key, connected, live) {
        if (connected && live) {
            failed = try {
                hubs.followSession(key)
                null
            } catch (e: HubException) {
                e.message
            }
        }
    }

    val status = session?.kind
    val blocked = status == SessionStatus.Blocked
    // The open step is the one the agent waits on; the harnesses write replies whole, so until
    // one arrives the session's own status is what says that it works.
    val open = messages?.lastOrNull { it.role == ChatRole.ACTION && !it.done && !it.engineChanged }
    val working = status == SessionStatus.Working && messages?.lastOrNull()?.let { it.role == ChatRole.ACTION && !it.done } != true
    val screen = rememberTerminal(hubs, key, live = blocked, QUESTION_LINES)
    val usable = live && machine.controllable
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    val agent = session?.agent ?: machine.name

    val trouble = when {
        !connected -> machine.describeStatus(LocalResources.current)
        !live && machine.snapshot != null -> stringResource(R.string.session_ended)
        else -> failed
    }

    Column(modifier) {
        if (messages == null && trouble == null) {
            Box(Modifier.weight(1f)) { Loading(stringResource(R.string.session_chat_loading), rail = Theme.space.x16) }
        } else {
            Conversation(
                // The step the agent waits on stands in the question at the end instead.
                if (blocked && open != null) messages.orEmpty() - open else messages.orEmpty(),
                search,
                list,
                empty = stringResource(R.string.session_chat_empty),
                Modifier.weight(1f),
                below = if (blocked || working) 1 else 0,
                moved = status,
                newest = {
                    if (blocked) {
                        item(key = "question") {
                            Card(Modifier.padding(top = Theme.space.x14)) {
                                CardHeader(
                                    open?.text ?: stringResource(R.string.session_question),
                                    stringResource(R.string.session_waits, agent, machine.name),
                                )
                                if (screen.text.isNotEmpty()) Well(screen.text.lines().takeLast(QUESTION_SHOWN).joinToString("\n"))
                                if (machine.readOnly) {
                                    Text(stringResource(R.string.read_only), style = Theme.type.label, color = Theme.colors.secondary)
                                } else {
                                    AnswerKeys(hubs, key, commands, enabled = usable)
                                }
                            }
                        }
                    } else if (working) {
                        item(key = "working") {
                            Loading(
                                stringResource(R.string.session_working, agent),
                                Modifier.padding(top = Theme.space.x8),
                                rail = Theme.size.none,
                            )
                        }
                    }
                },
            ) { message, modifier, highlight -> ProblemMessage(message.text, modifier, highlight = highlight) }
        }
        if (trouble != null) {
            Problem(trouble, rail = Theme.space.x16)
        } else if (machine.readOnly) {
            ReadOnlyLine(rail = Theme.space.x16)
        }
        if (!machine.readOnly) {
            TurnControls(hubs, key, session?.agent.orEmpty(), commands, enabled = usable, onNewSession)
        }
        Composer(
            value = prompt,
            onValueChange = onPrompt,
            placeholder = stringResource(R.string.prompt_hint, agent),
            onSend = {
                val text = prompt
                commands.send {
                    hubs.prompt(key, text)
                    // Only a delivered prompt leaves the field; a refused one stays to be sent again.
                    if (prompt == text) onPrompt("")
                    scope.launch { list.scrollToItem(0) }
                }
            },
            enabled = usable,
            // What interrupts every harness the hub reads.
            onStop = { commands.send { hubs.keys(key, listOf(escape.key)) } }.takeIf { status == SessionStatus.Working },
            maxLines = 4,
        )
    }
}

/** The repository a session works in and its branch, as the hub reads them. */
@Composable
private fun place(session: Session): String? {
    val repo = session.repo ?: return null
    return session.branch?.let { stringResource(R.string.repo_on_branch, repo, it) } ?: repo
}

/**
 * The model and effort of a session's next turn, where its harness takes them as slash commands;
 * the model's menu also says that provider and harness only change in a new session.
 */
@Composable
private fun TurnControls(
    hubs: HubRepository,
    key: SessionKey,
    harness: String,
    commands: Commands,
    enabled: Boolean,
    onNewSession: () -> Unit,
) {
    val choices = remember(harness) { turnChoices(harness) }
    var model by rememberSaveable(key) { mutableStateOf<String?>(null) }
    var effort by rememberSaveable(key) { mutableStateOf<String?>(null) }
    var choosingModel by remember { mutableStateOf(false) }
    var choosingEffort by remember { mutableStateOf(false) }
    Row(Modifier.padding(horizontal = Theme.space.x16), horizontalArrangement = Arrangement.spacedBy(Theme.space.x16)) {
        Box {
            PillButton(
                model ?: stringResource(R.string.turn_model),
                onClick = { choosingModel = true },
                kind = ButtonKind.Plain,
                small = true,
                enabled = enabled,
            )
            Menu(choosingModel, onDismiss = { choosingModel = false }) {
                for (choice in choices.models) {
                    MenuItem(choice.label, onClick = {
                        choosingModel = false
                        val command = modelCommand(harness, choice.value) ?: return@MenuItem
                        commands.send {
                            hubs.prompt(key, command)
                            model = choice.label
                        }
                    })
                }
                if (choices.models.isEmpty()) MenuLabel(stringResource(R.string.turn_model_in_terminal, harness))
                MenuLabel(stringResource(R.string.turn_fixed))
                MenuItem(stringResource(R.string.new_session), onClick = {
                    choosingModel = false
                    onNewSession()
                })
            }
        }
        if (choices.efforts.isNotEmpty()) {
            Box {
                PillButton(
                    effort ?: stringResource(R.string.turn_effort),
                    onClick = { choosingEffort = true },
                    kind = ButtonKind.Plain,
                    small = true,
                    enabled = enabled,
                )
                Menu(choosingEffort, onDismiss = { choosingEffort = false }) {
                    for (choice in choices.efforts) {
                        MenuItem(choice.label, onClick = {
                            choosingEffort = false
                            val command = effortCommand(harness, choice.value) ?: return@MenuItem
                            commands.send {
                                hubs.prompt(key, command)
                                effort = choice.label
                            }
                        })
                    }
                }
            }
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
    prompt: String,
    onPrompt: (String) -> Unit,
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
            onValueChange = onPrompt,
            placeholder = stringResource(R.string.prompt_hint, session?.agent ?: machine.name),
            onSend = {
                val text = prompt
                commands.send {
                    hubs.prompt(key, text)
                    // Only a delivered prompt leaves the field; a refused one stays to be sent again.
                    if (prompt == text) onPrompt("")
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
