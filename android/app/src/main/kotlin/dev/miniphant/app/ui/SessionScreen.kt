package dev.miniphant.app.ui

import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.withStarted
import dev.miniphant.app.Asked
import dev.miniphant.app.Drafts
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.OpenPage
import dev.miniphant.app.PagePlace
import dev.miniphant.app.Questions
import dev.miniphant.app.R
import dev.miniphant.app.SentFiles
import dev.miniphant.app.SessionKey
import dev.miniphant.app.defaultQuickPrompts
import dev.miniphant.app.describeStatus
import dev.miniphant.app.folderName
import dev.miniphant.app.inShort
import dev.miniphant.app.runs
import dev.miniphant.app.showsPages
import dev.miniphant.app.spoken
import dev.miniphant.app.tellsSubagents
import dev.miniphant.app.terminal.Terminal
import dev.miniphant.app.terminal.TerminalView
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.InputArea
import uniffi.mphant_ffi.NewSession
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Unsent
import uniffi.mphant_ffi.agentAbout

/** Where the menu of a session leads. */
class SessionWays(
    /** The shell beside the agent, over this session. */
    val terminal: suspend () -> Unit,
    /** What the agent itself shows in its terminal. */
    val agentScreen: () -> Unit,
    val execution: () -> Unit,
    val subagents: () -> Unit,
    /** The conversation of one of them. */
    val subagent: (String) -> Unit,
    val files: () -> Unit,
    val changes: () -> Unit,
    /** Another session, in place of this one. */
    val open: (SessionKey) -> Unit,
    val quickPrompts: () -> Unit,
    /** A page that the session leads to. */
    val page: (PagePlace) -> Unit,
    /** The page that was left to write about it, while there is one out of sight. */
    val pageAgain: (() -> Unit)?,
    val back: () -> Unit,
)

/** What the pages of a session share: the machine, the session while it is there, and as it was last seen. */
class SessionOf(val machine: MachineState, val key: SessionKey, val current: Session?, val known: Session?) {
    val name: String get() = known?.name ?: machine.name
    val agent: String? get() = known?.agent
    val usable: Boolean get() = current != null && machine.controllable

    /** Its agent does nothing now. */
    val atRest: Boolean get() = current == null || current.status == SessionStatus.IDLE || current.status == SessionStatus.DONE

    /** Something can be said to it, now or once the machine is there again. */
    val writable: Boolean get() = current != null && !machine.readOnly
}

/** The session [key], for a page about it; null once its machine is gone, when [onBack] is called. */
@Composable
fun rememberSession(hubs: HubRepository, machine: MachineState?, key: SessionKey, onBack: () -> Unit): SessionOf? {
    val session = rememberSessionOf(machine, key, onBack) ?: return null
    // Looked at with the app in front, a session that finished is no news on any device.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, session.current?.status) {
        if (session.current?.status != SessionStatus.DONE) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { hubs.seen(key) }
    }
    return session
}

/** The same for what does not show how the session goes. */
@Composable
fun rememberSessionOf(machine: MachineState?, key: SessionKey, onBack: () -> Unit): SessionOf? {
    if (machine == null) {
        // The machine was removed, e.g. before a notification about it was tapped.
        LaunchedEffect(Unit) { onBack() }
        return null
    }
    val current = machine.sessions.find { it.id == key.sessionId }
    // Keeps the title in place after the session ends.
    val lastSeen = remember { Ref<Session>() }
    if (current != null) lastSeen.value = current
    return SessionOf(machine, key, current, lastSeen.value)
}

/** How long an agent may take until its conversation can be read; one that never can be is its terminal instead. */
private const val UNREADABLE_MILLIS = 8_000L

/** How long a session stays a conversation without its agent: one that goes on is there before its agent runs. */
private const val AGENTLESS_MILLIS = 2_000L

/** One session: its conversation, or for a shell, and an agent the hub cannot read, its terminal. */
@Composable
fun SessionScreen(
    hubs: HubRepository,
    questions: Questions,
    habits: Habits,
    drafts: Drafts,
    sent: SentFiles,
    machine: MachineState?,
    key: SessionKey,
    ways: SessionWays,
    page: OpenPage,
    /** The field is to be opened, until [onWriting]. */
    writes: Boolean,
    onWriting: () -> Unit,
) {
    val session = rememberSession(hubs, machine, key, ways.back) ?: return
    val commands = rememberCommands()
    var unreadable by rememberSaveable { mutableStateOf(false) }
    val chat = session.known?.chat == true
    LaunchedEffect(chat, session.agent) {
        unreadable = false
        if (!chat && session.agent != null) {
            delay(UNREADABLE_MILLIS)
            unreadable = true
        }
    }
    val goOn = rememberGoOn(hubs, habits, drafts, session, commands, ways)
    var talked by remember { mutableStateOf(false) }
    LaunchedEffect(session.agent) {
        if (session.agent == null && talked) delay(AGENTLESS_MILLIS)
        talked = session.agent != null
    }
    // Until the list is there nobody knows which of the two it is.
    val shell = session.known != null && session.agent == null && !talked
    if (shell || unreadable) {
        TerminalScreen(
            hubs, habits, drafts, session.machine, key, session.current, session.name, session.agent, commands, ways.back, goOn,
        ) { SessionMenu(hubs, session, commands, ways, steps = null, conversation = false) }
        return
    }
    ConversationScreen(hubs, questions, habits, drafts, sent, session, commands, ways, goOn, page, writes, onWriting)
}

/**
 * How to go on once [session] has ended: with its conversation, under the
 * number it had, so that all that led to it leads there again; or for a shell
 * with a new one in its folder. Null while it runs, and where nothing is known of it.
 */
@Composable
private fun rememberGoOn(
    hubs: HubRepository,
    habits: Habits,
    drafts: Drafts,
    session: SessionOf,
    commands: Commands,
    ways: SessionWays,
): Pair<String, () -> Unit>? {
    val viewport = rememberViewport()
    val known = session.known ?: return null
    val key = session.key
    if (session.current != null || !session.machine.controllable) return null
    val conversation = known.conversation
    if (known.agent != null && conversation == null) return null
    return stringResource(if (known.agent == null) R.string.session_new_shell else R.string.session_go_on) to {
        commands.send {
            val opened = hubs.newSession(
                key.machineId,
                NewSession(
                    known.cwd ?: "~",
                    known.agent,
                    viewport = viewport(known.agent),
                    vim = habits.vim.value,
                    resume = conversation,
                    was = key.sessionId.takeIf { conversation != null },
                ),
            )
            val now = SessionKey(key.machineId, opened)
            drafts.move(key, now)
            ways.open(now)
        }
    }
}

/** The rest of what can be done with a session. A [conversation] can be searched, and has a shell, its agent's screen and its steps behind it; while its agent [turns], it can be stopped. */
@Composable
private fun SessionMenu(
    hubs: HubRepository,
    session: SessionOf,
    commands: Commands,
    ways: SessionWays,
    steps: Int?,
    conversation: Boolean,
    turns: Boolean = false,
    onSearch: () -> Unit = {},
) {
    var open by remember { mutableStateOf(false) }
    var renaming by rememberSaveable { mutableStateOf(false) }
    var closing by rememberSaveable { mutableStateOf(false) }
    var pages by rememberSaveable { mutableStateOf(false) }
    val current = session.current
    val key = session.key
    fun then(act: () -> Unit): () -> Unit = {
        open = false
        act()
    }
    Box {
        IconAction(R.drawable.ic_ellipsis, stringResource(R.string.actions_for, session.name), onClick = { open = true })
        Menu(open, onDismiss = { open = false }) {
            if (conversation) {
                MenuItem(
                    stringResource(R.string.terminal),
                    then { commands.send(ways.terminal) },
                    icon = R.drawable.ic_square_terminal,
                    enabled = session.usable,
                )
                MenuItem(stringResource(R.string.agent_screen), then(ways.agentScreen), icon = R.drawable.ic_app_window)
                MenuItem(
                    stringResource(R.string.execution),
                    then(ways.execution),
                    icon = R.drawable.ic_activity,
                    value = steps?.takeIf { it > 0 }?.let { count ->
                        { Text(pluralStringResource(R.plurals.steps_count, count, count), style = Theme.type.second, color = Theme.colors.tertiary) }
                    },
                )
                if (session.machine.tellsSubagents) {
                    val atWork = current?.subagents?.toInt() ?: 0
                    MenuItem(
                        stringResource(R.string.subagents),
                        then(ways.subagents),
                        icon = R.drawable.ic_bot,
                        value = if (atWork > 0) ({ SubagentCount(atWork) }) else null,
                    )
                }
            }
            MenuItem(stringResource(R.string.files), then(ways.files), icon = R.drawable.ic_folder)
            val changes = session.known?.changes
            MenuItem(
                stringResource(R.string.changes),
                then(ways.changes),
                icon = R.drawable.ic_file_diff,
                enabled = session.known?.repo != null,
                value = changes?.takeIf { it.files > 0u }?.let { { Counts(it.added.toInt(), it.removed.toInt()) } },
            )
            if (session.machine.showsPages) {
                MenuItem(stringResource(R.string.pages), then { pages = true }, icon = R.drawable.ic_globe, enabled = session.usable)
            }
            if (!conversation) {
                MenuItem(
                    stringResource(R.string.new_shell_here),
                    then {
                        val cwd = current?.cwd ?: return@then
                        commands.send { ways.open(SessionKey(key.machineId, hubs.newSession(key.machineId, NewSession(cwd)))) }
                    },
                    icon = R.drawable.ic_plus,
                    enabled = session.usable && current?.cwd != null,
                )
            }
            Line(Modifier.padding(horizontal = Theme.space.x18, vertical = Theme.space.x6))
            if (conversation) MenuItem(stringResource(R.string.search), then(onSearch), icon = R.drawable.ic_search)
            val pinned = session.known?.pinned == true
            MenuItem(
                stringResource(if (pinned) R.string.unpin else R.string.pin),
                then { commands.send { hubs.pinSession(key, !pinned) } },
                icon = R.drawable.ic_pin,
                enabled = session.usable,
            )
            MenuItem(stringResource(R.string.rename), then { renaming = true }, icon = R.drawable.ic_pencil, enabled = session.usable)
            if (conversation) {
                MenuItem(
                    stringResource(R.string.stop),
                    then { commands.send { hubs.stop(key) } },
                    icon = R.drawable.ic_circle_stop,
                    enabled = session.usable && turns,
                )
            }
            MenuItem(stringResource(R.string.close), then { closing = true }, icon = R.drawable.ic_x, enabled = session.usable, danger = true)
        }
    }
    if (pages) PagesSheet(hubs, session, ways.page, onDismiss = { pages = false })
    if (renaming && current != null) {
        RenameSession(current, onDismiss = { renaming = false }) { chosen ->
            renaming = false
            commands.send { hubs.renameSession(key, chosen) }
        }
    }
    if (closing) {
        CloseSession(session.name, session.known?.worktree == true, onDismiss = { closing = false }) { removeWorktree ->
            closing = false
            commands.send {
                hubs.closeSession(key, removeWorktree)
                ways.back()
            }
        }
    }
}

@Composable
fun RenameSession(session: Session, onDismiss: () -> Unit, onRename: (String?) -> Unit) {
    var name by rememberSaveable { mutableStateOf(session.name) }
    Sheet(
        title = stringResource(R.string.session_rename_title),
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
        Field(name, { name = it }, stringResource(R.string.session_name), hint = stringResource(R.string.session_rename_hint))
    }
}

/** Asks before a session is ended, and whether the working tree goes too where the hub made one for it ([worktree]). */
@Composable
fun CloseSession(name: String, worktree: Boolean, onDismiss: () -> Unit, onClose: (removeWorktree: Boolean) -> Unit) {
    val title = stringResource(R.string.close_session_title, name)
    val text = stringResource(R.string.close_session_body)
    if (!worktree) {
        ConfirmDialog(title, text, confirm = stringResource(R.string.close), onConfirm = { onClose(false) }, onDismiss = onDismiss)
        return
    }
    Sheet(
        title = title,
        onDismiss = onDismiss,
        text = text,
        buttons = { PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f)) },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            PillButton(stringResource(R.string.close_keep_worktree), { onClose(false) }, Modifier.fillMaxWidth())
            PillButton(stringResource(R.string.close_remove_worktree), { onClose(true) }, Modifier.fillMaxWidth(), kind = ButtonKind.Danger)
        }
    }
}

/** How long an agent's field has to be out of sight before what covers it counts as a dialog. */
private const val COVERED_MILLIS = 1_000L

/** How long an agent at rest may take until the conversation has what was sent to it. */
private const val LANDS_MILLIS = 3_000L

/** What an agent opens so soon after something was said to it here is what the user asked it for. */
private const val ASKED_FOR_MILLIS = 5_000L

/** The number of the user's last message, -1 without one. */
private fun List<ChatMessage>.lastSaid(): Long = findLast { it.role == ChatRole.USER }?.seq?.toLong() ?: -1

/** Whether [terminal]'s agent shows something of its own over its text field, and where; the whole screen without an area. */
private class Dialog(val area: InputArea?)

@Composable
private fun rememberDialog(terminal: Terminal?, working: Boolean): Dialog? {
    val state = terminal?.state
    val area = state?.input
    // Between two pictures of a terminal the field may be gone for a moment.
    val gone = state != null && state.agent != null && area == null && !working && terminal.detached == null
    var covered by remember(terminal) { mutableStateOf(false) }
    LaunchedEffect(terminal, gone) {
        covered = false
        if (gone) {
            delay(COVERED_MILLIS)
            covered = true
        }
    }
    return when {
        terminal?.detached != null -> null
        area?.dialog == true -> Dialog(area)
        gone && covered -> Dialog(null)
        else -> null
    }
}

/** The conversation [key] as far as it is there, followed while this is in the composition, and why it is not when it is not. [atRest] as in [settled]. */
@Composable
fun rememberChat(hubs: HubRepository, key: SessionKey, live: Boolean, atRest: Boolean): Pair<List<ChatMessage>?, String?> {
    val chats by hubs.sessionChats.collectAsStateWithLifecycle()
    var failed by remember(key) { mutableStateOf<String?>(null) }
    DisposableEffect(key) {
        hubs.watchSession(key)
        onDispose { hubs.unwatchSession(key) }
    }
    // The hub follows a session for one connection, so every new one asks again.
    LaunchedEffect(key, live) {
        if (!live) return@LaunchedEffect
        failed = try {
            hubs.followSession(key)
            null
        } catch (e: HubException) {
            e.message
        }
    }
    val messages = chats[key]
    return remember(messages, atRest) { messages?.settled(atRest) } to failed
}

/** How long the last words of a turn may take after the agent is at rest. */
private const val LAST_WORDS_MILLIS = 500L

/** Has a screen reader say what the agent [asked], and once it is not [working] any more, that it finished and what its answer begins with. */
@Composable
private fun Told(asked: Asked?, working: Boolean, blocked: Boolean, live: Boolean, messages: List<ChatMessage>, agent: String) {
    val view = LocalView.current
    val resources = LocalResources.current
    val question = asked?.let { it.question?.spoken(resources) ?: resources.getString(R.string.waiting_for_answer) }
    LaunchedEffect(question) { if (question != null) view.say(question) }
    val said by rememberUpdatedState(messages)
    val worked = remember { Ref<Boolean>() }
    LaunchedEffect(working, blocked) {
        if (working) worked.value = true
        if (working || blocked || !live || worked.value != true) return@LaunchedEffect
        worked.value = false
        delay(LAST_WORDS_MILLIS)
        val last = said.lastOrNull()
        val finished = resources.getString(R.string.notification_finished_title, agent)
        view.say(
            when (last?.role) {
                ChatRole.STOPPED -> resources.getString(R.string.chat_stopped)
                ChatRole.AGENT -> listOfNotNull(finished, wordsOf(parsed(last.text)).firstOrNull()?.let(::inShort)).joinToString(". ")
                else -> finished
            },
        )
    }
}

/** What the sheets over a conversation show; one at a time. */
private sealed interface Over {
    data object Agent : Over

    data object Commands : Over

    data object Prompts : Over

    data class Step(val message: ChatMessage) : Over
}

/** How much of the height a terminal gets when it is made to fit the sheet it is shown in. */
private const val TERMINAL_SHARE = 0.75f

/**
 * A session's conversation as its harness wrote it down. While the agent
 * works, what it says it does stands under the messages. Below is the field
 * to talk to it, or in its place what it asks, with its answers; and over
 * that, as a sheet, what the agent opens itself.
 */
@Composable
private fun ConversationScreen(
    hubs: HubRepository,
    questions: Questions,
    habits: Habits,
    drafts: Drafts,
    sent: SentFiles,
    session: SessionOf,
    commands: Commands,
    ways: SessionWays,
    goOn: Pair<String, () -> Unit>?,
    page: OpenPage,
    writes: Boolean,
    onWriting: () -> Unit,
) {
    val machine = session.machine
    val key = session.key
    val live = session.current != null
    val resources = LocalResources.current
    // What the agent does and its dialogs come from it, so it is attached for the whole screen.
    val terminal = rememberTerminal(hubs, key, live)
    val (messages, failed) = rememberChat(hubs, key, live && machine.connected && session.known?.chat == true, session.atRest)
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)

    val status = session.current?.status
    val blocked = status == SessionStatus.BLOCKED
    val askedAbout = messages.orEmpty().askedAbout(blocked)
    val working = status == SessionStatus.WORKING
    val subagents = session.current?.subagents?.toInt() ?: 0
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { questions.look { awaitCancellation() } } }
    val allAsked by questions.asked.collectAsStateWithLifecycle()
    val answered by questions.answered.collectAsStateWithLifecycle()
    val asked = allAsked[key]?.takeIf { blocked }
    val answerable = asked?.question?.choices?.isNotEmpty() == true

    // The agent's own dialog, unless its question is answered on the card or the user put it away.
    val dialog = rememberDialog(terminal, working)
    val opened = dialog != null
    var wanted by remember(key) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(opened) { if (!opened) wanted = null }
    val sheet = dialog?.takeIf { wanted ?: (!answerable && (!blocked || asked != null)) }

    var over by remember { mutableStateOf<Over?>(null) }
    var sends by remember(key) { mutableIntStateOf(0) }
    var saidAt by remember(key) { mutableLongStateOf(-ASKED_FOR_MILLIS) }
    val draft = drafts.of(key)
    val agentTitle = session.known?.runs(resources) ?: machine.name
    val used = session.known?.context
    val said = terminal?.state?.agent?.about
    val about = remember(said, used) { agentAbout(said.orEmpty(), used) }
    val activity = terminal?.state?.agent?.activity
    // Its subagents go on without it: then there is no turn to stop, and nothing it does itself.
    val turns = working && (subagents == 0 || activity != null)
    val problem = when {
        !machine.connected -> machine.describeStatus(resources)
        session.current == null && machine.snapshot != null -> stringResource(R.string.session_ended)
        else -> failed
    }
    Told(asked, working, blocked, live, messages.orEmpty(), agentTitle)
    val prompts by habits.quickPrompts.flow.collectAsStateWithLifecycle()
    val returnSends by habits.returnSends.flow.collectAsStateWithLifecycle()
    val stepsOpen by habits.stepsOpen.flow.collectAsStateWithLifecycle()
    val steps = remember(messages) { messages.orEmpty().count { it.role == ChatRole.ACTION } }
    val list = rememberLazyListState()
    val focus = remember { FocusRequester() }
    val context = LocalContext.current
    val density = LocalDensity.current
    val keyboard = LocalSoftwareKeyboardController.current

    BoxWithConstraints(Modifier.fillMaxSize()) {
        // Only the sheet shows the terminal. Asked for or touched here, it gives it this phone's size.
        val size = with(density) {
            TerminalView.sizeIn(context, (maxWidth - Theme.space.x32).roundToPx(), (maxHeight * TERMINAL_SHARE).roundToPx(), null)
        }
        val ime = WindowInsets.ime
        val covers = sheet != null
        val covered = remember { Ref<Boolean>() }
        LaunchedEffect(covers) {
            if (covers && (wanted == true || SystemClock.elapsedRealtime() - saidAt < ASKED_FOR_MILLIS)) terminal?.fit(size)
            if (!covers && covered.value == true) {
                terminal?.unseen()
                // The keyboard that wrote into the sheet is the field's again.
                if (!blocked && ime.getBottom(density) > 0) focus.requestFocus()
            }
            covered.value = covers
        }
        LaunchedEffect(key) { drafts.keepWhileWriting(key) }
        val asksFirst = stringResource(R.string.session_asks_first)
        val late = stringResource(R.string.unsent_late)
        val unknown = stringResource(R.string.unsent_unknown)
        val returned = draft.returned
        LaunchedEffect(returned) {
            if (returned == null) return@LaunchedEffect
            // It stands for a moment only, so somebody has to be looking.
            lifecycle.withStarted {}
            when (returned) {
                // A harness may ask something before its first message, such as whether to trust the folder.
                is Unsent.Refused if blocked -> commands.report(asksFirst)
                // That the session has ended stands there already.
                is Unsent.Refused -> if (live) commands.report(returned.reason)
                Unsent.Late -> commands.report(late)
                Unsent.Unknown -> commands.report(unknown)
            }
            draft.returned = null
            drafts.keep()
        }
        val notice = commands.refusals.currentSnackbarData
        LaunchedEffect(notice) {
            if (notice == null) return@LaunchedEffect
            // Who goes on writing has read it.
            snapshotFlow { draft.text to draft.attachments.size }.drop(1).first()
            notice.dismiss()
        }
        LaunchedEffect(blocked) { if (!blocked && commands.refusals.currentSnackbarData?.visuals?.message == asksFirst) commands.dismiss() }
        val onTheWay = draft.missing(messages.orEmpty())
        LaunchedEffect(draft.landing, onTheWay, working) {
            if (draft.landing.isEmpty()) return@LaunchedEffect
            if (onTheWay.isNotEmpty()) {
                if (working || draft.waiting.isNotEmpty()) return@LaunchedEffect
                delay(LANDS_MILLIS)
            }
            draft.landed()
        }
        DisposableEffect(draft, machine.connected) { onDispose(draft::unfollowed) }
        fun send(prompt: String, sent: () -> Unit = {}) {
            if (commands.busy) return
            commands.send {
                terminal?.unseen()
                saidAt = SystemClock.elapsedRealtime()
                try {
                    hubs.prompt(key, prompt)
                } catch (e: HubException) {
                    if (!blocked) throw e
                    commands.report(asksFirst)
                    return@send
                }
                // Only a delivered prompt leaves the field; a refused one stays to be sent again.
                sent()
                sends++
            }
        }
        fun write(text: String) {
            draft.text = text
            over = null
            focus.requestFocus()
            keyboard?.show()
        }
        val notEmpty = stringResource(R.string.context_not_empty)
        fun shorten(command: String) {
            if (!draft.begin(command)) return commands.report(notEmpty)
            focus.requestFocus()
            keyboard?.show()
        }
        val crowded = rememberCrowded()
        val served = rememberServed(hubs, session, shows = machine.showsPages && session.usable, rest = !working)
        val files = remember(key) { SessionFiles(hubs, key) }
        val sentFiles = remember(key) { FilesOf(sent, key) }
        CompositionLocalProvider(LocalFiles provides files, LocalFilesOf provides sentFiles) {
            Page(
                top = {
                    if (search.open) {
                        val loaded = messages.orEmpty().size
                        SearchBar(search, if (loaded == 0) stringResource(R.string.search_conversation) else pluralStringResource(R.plurals.search_messages, loaded, loaded))
                    } else {
                        DetailBar(
                            session.name,
                            ways.back,
                            second = listOfNotNull(agentTitle, session.known?.cwd?.let(::folderName)).joinToString(" · "),
                            mark = { AgentMark(session.agent, tint = Theme.colors.ink) },
                        ) {
                            IconAction(
                                R.drawable.ic_square_terminal,
                                stringResource(R.string.terminal),
                                onClick = { commands.send(ways.terminal) },
                                enabled = session.usable,
                            )
                            SessionMenu(hubs, session, commands, ways, steps, conversation = true, turns = turns, onSearch = search::show)
                        }
                    }
                },
                keyboard = true,
            ) { padding ->
                Column(Modifier.fillMaxSize().padding(padding)) {
                    if (messages == null && problem == null) {
                        Box(Modifier.weight(1f)) { Loading(stringResource(R.string.session_chat_loading)) }
                    } else {
                        Conversation(
                            messages.orEmpty(),
                            search,
                            list,
                            // Before it was read nobody knows whether there is a first message.
                            empty = if (messages == null) "" else stringResource(if (live && !machine.readOnly) R.string.session_chat_empty else R.string.session_chat_none),
                            Modifier.weight(1f),
                            below = onTheWay.size + (if (subagents > 0) 1 else 0) + if (turns) 1 else 0,
                            moved = status to answered[key]?.size,
                            sent = sends,
                            running = working || blocked,
                            asked = askedAbout,
                            stepsOpen = stepsOpen,
                            answered = answered[key].orEmpty(),
                            onStep = { over = Over.Step(it) },
                            newest = {
                                items(onTheWay.asReversed(), key = { "sent/${it.key}" }) { sent ->
                                    val waits = !sent.sent && !machine.connected
                                    OnItsWay(sent, onTakeBack = { commands.send { drafts.takeBack(key, sent) } }.takeIf { waits })
                                }
                                if (subagents > 0) item(key = "subagents") { SubagentsAtWork(subagents, ways.subagents) }
                                if (!turns) return@Conversation
                                item(key = "working") {
                                    Loading(
                                        activity ?: stringResource(R.string.session_working, agentTitle),
                                        Modifier.padding(top = Theme.space.x14),
                                        rail = Theme.size.none,
                                        tight = true,
                                    )
                                }
                            },
                        )
                    }
                    // As tall as it needs to be, before the conversation gets the rest.
                    Column {
                        if (!machine.connected) {
                            Away(machine)
                        } else if (!live && machine.snapshot != null) {
                            Ended(stringResource(R.string.session_ended), goOn)
                        } else if (problem != null) {
                            Problem(problem)
                        } else if (machine.readOnly) {
                            ReadOnlyLine()
                        }
                        Reported(commands)
                        if (blocked && (asked != null || sheet == null)) {
                            // It takes the place of the field that was typed into.
                            LaunchedEffect(Unit) { keyboard?.hide() }
                            Panel(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8)) {
                                Column(Modifier.padding(Theme.space.x16)) {
                                    if (asked == null) {
                                        Loading(stringResource(R.string.reading_question), rail = Theme.size.none)
                                    } else {
                                        Ask(questions, key, asked, commands, onScreen = { if (opened) wanted = true else ways.agentScreen() }, enabled = session.usable)
                                    }
                                }
                            }
                        } else {
                            CommandOffers(
                                hubs,
                                key,
                                if (session.usable) draft.text else "",
                                onRun = { command -> send(command) { draft.text = "" } },
                                onWrite = { write("$it ") },
                                Modifier.weight(1f, fill = false),
                            )
                            if (!crowded) PageChips(page, session, served, ways.pageAgain, ways.page)
                            LaunchedEffect(writes) {
                                if (!writes) return@LaunchedEffect
                                onWriting()
                                focus.requestFocus()
                                keyboard?.show()
                            }
                            val picker = rememberPicker(drafts, commands) { uris ->
                                for (uri in uris) drafts.attach(draft, machine.id, uri, commands::report)
                            }
                            Composer(
                                draft,
                                session.agent,
                                placeholder = stringResource(R.string.prompt_hint, agentTitle),
                                returnSends = returnSends,
                                onSend = {
                                    commands.send {
                                        terminal?.unseen()
                                        saidAt = SystemClock.elapsedRealtime()
                                        drafts.send(key, after = messages?.takeIf { machine.connected }?.lastSaid())
                                        sends++
                                    }
                                },
                                onRemove = { drafts.remove(draft, it) },
                                onRetry = { drafts.retry(draft, it, machine.id, commands::report) },
                                // A dialog that was put away stands in the way of anything else said to the agent.
                                onAgent = { if (opened) wanted = true else over = Over.Agent },
                                enabled = session.writable,
                                there = session.usable,
                                onStop = { commands.send { hubs.stop(key) } }.takeIf { turns && session.usable },
                                about = about.joinToString(" · "),
                                context = used,
                                onShorten = ::shorten,
                                focus = focus,
                            ) { close ->
                                AttachItems(picker, session.usable, close)
                                Line(Modifier.padding(horizontal = Theme.space.x18, vertical = Theme.space.x6))
                                MenuItem(
                                    stringResource(R.string.commands),
                                    onClick = {
                                        close()
                                        over = Over.Commands
                                    },
                                    enabled = session.usable,
                                    icon = R.drawable.ic_square_slash,
                                )
                                MenuItem(
                                    stringResource(R.string.quick_prompts),
                                    onClick = {
                                        close()
                                        over = Over.Prompts
                                    },
                                    icon = R.drawable.ic_zap,
                                )
                            }
                        }
                    }
                }
            }
        }
        if (sheet != null && terminal != null) {
            BackHandler { wanted = false }
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = Theme.SCRIM)).pointerInput(Unit) { detectTapGestures { wanted = false } })
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().imePadding()) {
                DialogSheet(
                    terminal,
                    session.agent,
                    agentTitle,
                    sheet.area,
                    session.usable,
                    commands,
                    onTouch = { terminal.fit(size) },
                    onHide = { wanted = false },
                )
            }
        }
        when (val shown = over) {
            null -> {}
            Over.Agent -> AgentSheet(
                hubs,
                key,
                session.agent,
                agentTitle,
                about,
                onRun = {
                    over = null
                    send(it)
                },
                onMode = { commands.send { hubs.keys(key, "shift+tab") } },
                onCommands = { over = Over.Commands },
                onDismiss = { over = null },
            )
            Over.Commands -> CommandsSheet(
                hubs,
                key,
                onRun = {
                    over = null
                    send(it)
                },
                onWrite = { write("$it ") },
                onDismiss = { over = null },
            )
            Over.Prompts -> PromptsSheet(
                prompts ?: defaultQuickPrompts(resources),
                onPick = { write(if (draft.text.isBlank()) it.text else "${draft.text.trimEnd()}\n${it.text}") },
                onEdit = {
                    over = null
                    ways.quickPrompts()
                },
                onDismiss = { over = null },
            )
            is Over.Step -> StepSheet(
                hubs,
                key,
                messages?.find { it.seq == shown.message.seq } ?: shown.message,
                waits = shown.message.seq == askedAbout?.seq,
                session = session,
                onSubagent = ways.subagent,
                onDismiss = { over = null },
            )
        }
    }
}
