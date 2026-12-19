package dev.miniphant.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.SnapshotStateMap
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.ChatBlock
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.StepLine
import uniffi.mphant_ffi.chatBlocks

/**
 * The conversation with a bot: what was said, what the bot did, what it may
 * only do once allowed, and a field to say more. A turn that failed says
 * why, with what helps beneath it: [onEdit] leads to the bot's engine and
 * [onVoice] to the voice model its calls use.
 */
@Composable
fun ChatPane(
    hubs: HubRepository,
    machine: MachineState,
    bot: Bot,
    commands: Commands,
    onEdit: () -> Unit,
    onVoice: () -> Unit,
    onBrowser: () -> Unit,
    onCall: () -> Unit,
    search: Search,
    modifier: Modifier = Modifier,
) {
    val key = BotKey(machine.id, bot.name)
    val chats by hubs.chats.collectAsStateWithLifecycle()
    val messages = chats[key].orEmpty()
    val approvals = machine.approvals.filter { it.bot == bot.name }
    val connected = machine.status is Status.Connected

    // Messages only arrive while connected, so every new connection starts
    // by fetching what was said in the meantime.
    LaunchedEffect(key, connected) {
        if (connected) commands.ask { hubs.loadChat(key) }
    }

    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    // Seen down to the newest message while it is on screen at the end of the
    // list with the app in front: every device then withdraws its notifications.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val newest by rememberUpdatedState(messages.lastOrNull()?.seq)
    LaunchedEffect(key, list) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            snapshotFlow { newest.takeIf { !list.canScrollBackward } }
                .filterNotNull()
                .distinctUntilChanged()
                .collect { seq -> hubs.seen(key, seq) }
        }
    }
    var draft by rememberSaveable(key) { mutableStateOf("") }
    val standings = remember(messages) { standings(messages) }
    // For each key stored from here, the newest message there was then: the
    // problems up to it that asked for that key are dealt with.
    val keyed = rememberSaveable(key, saver = keyedSaver) { mutableStateMapOf() }

    Column(modifier) {
        Conversation(
            messages,
            search,
            list,
            empty = stringResource(R.string.chat_empty, bot.title),
            Modifier.weight(1f),
            below = approvals.size,
            moved = bot.busy,
            running = bot.busy,
            newest = {
                items(approvals.asReversed(), key = { "approval/${it.id}" }) { approval ->
                    ApprovalCard(
                        hubs,
                        machine,
                        approval,
                        commands,
                        Modifier.padding(top = Theme.space.x14),
                        onBrowser = onBrowser,
                    )
                }
            },
        ) { message, modifier, highlight ->
            val standing = standings[message.seq]
            val problem = message.problem
            val secret = problem?.secret
            BotProblem(
                hubs,
                machine,
                key,
                message,
                commands,
                onChangeEngine = onEdit,
                onVoice = onVoice,
                modifier,
                open = standing?.open == true,
                fixed = (standing?.engineChanged == true && problem?.voice != true) ||
                    (secret != null && message.seq.toLong() <= (keyed[secret] ?: -1L)),
                busy = bot.busy,
                onKeyStored = {
                    if (secret != null) keyed[secret] = messages.lastOrNull()?.seq?.toLong() ?: 0L
                },
                highlight = highlight,
            )
        }

        if (!connected) {
            Problem(machine.describeStatus(LocalResources.current), rail = Theme.space.x16)
        } else if (machine.readOnly) {
            ReadOnlyLine(rail = Theme.space.x16)
        }
        val stop = { commands.send { hubs.stop(key) } }
        Composer(
            value = draft,
            onValueChange = { draft = it },
            placeholder = stringResource(R.string.chat_hint, bot.title),
            onSend = {
                val text = draft.trim()
                commands.send {
                    hubs.say(key, text)
                    // Only a message the hub took leaves the field. A busy bot answers it afterwards.
                    if (draft.trim() == text) draft = ""
                    scope.launch { list.scrollToItem(0) }
                }
            },
            enabled = machine.controllable,
            onStop = stop.takeIf { bot.busy },
            more = if (machine.controllable) listOf(ComposerAction(stringResource(R.string.composer_call, bot.title), onCall)) else emptyList(),
            leading = {
                if (machine.controllable && bot.modes.size > 1) PermissionSwitch(hubs, key, bot, commands)
            },
        )
    }
}

/**
 * The modes in which the bot's harness still asks before it acts; the hub
 * offers no others, and none for an engine that cannot switch.
 */
@Composable
private fun PermissionSwitch(hubs: HubRepository, key: BotKey, bot: Bot, commands: Commands) {
    val current = bot.modes.firstOrNull { it.id == bot.mode } ?: bot.modes.first()
    ComposerSelect(current.name, stringResource(R.string.permission_mode)) { close ->
        MenuLabel(stringResource(R.string.permission_modes, bot.title))
        for (mode in bot.modes) {
            MenuItem(mode.name, onClick = {
                close()
                commands.send { hubs.setBotMode(key, mode.id) }
            })
        }
    }
}

/**
 * A conversation, newest at the bottom: what was said, what was done, and
 * below the newest message the [below] entries [newest] adds, such as what
 * waits for an answer. While the user follows it, it moves along with what
 * is added and with [moved]; further up it is left alone. [search] looks
 * through the messages. A problem is drawn by [problem], which knows what
 * can be done about it.
 */
@Composable
fun Conversation(
    messages: List<ChatMessage>,
    search: Search,
    list: LazyListState,
    empty: String,
    modifier: Modifier = Modifier,
    below: Int = 0,
    moved: Any? = null,
    running: Boolean = false,
    newest: LazyListScope.() -> Unit = {},
    problem: @Composable (message: ChatMessage, modifier: Modifier, highlight: Highlight?) -> Unit,
) {
    // The list keeps showing the entry the user is at, which is the newest
    // one only until something is added below it. So while they follow the
    // conversation the list is moved along, and further up it is left alone.
    // Which of the two it is, is settled when a scroll ends: afterwards,
    // added entries look the same as having scrolled away from them.
    var following by remember { mutableStateOf(true) }
    LaunchedEffect(list) {
        snapshotFlow { list.isScrollInProgress }.collect { scrolling ->
            if (!scrolling) following = !list.canScrollBackward
        }
    }
    val query = search.looking
    LaunchedEffect(messages.lastOrNull(), below, moved) {
        if (following && query == null) list.scrollToItem(0)
    }

    // How many matches each message has, oldest first, and so where the current one is.
    val counts = remember(messages, query) { if (query == null) emptyList() else messages.map { it.matches(query) } }
    val total = counts.sum()
    SideEffect { search.total = total }
    val current = if (query == null) -1 else search.current
    // The message holding the current match, and how many matches come before it.
    val (holder, before) = remember(counts, current) {
        var skipped = 0
        var at = -1
        for ((index, count) in counts.withIndex()) {
            if (current < skipped + count) {
                at = index
                break
            }
            skipped += count
        }
        at to skipped
    }
    // Steps of a finished turn fold into one line; those opened, by their first step.
    val folds = remember(messages, running) { folds(messages, running) }
    val opened = rememberSaveable(saver = openedSaver) { mutableStateMapOf() }
    val scope = rememberCoroutineScope()
    // Opening or folding steps keeps their summary line, and so everything
    // above it, where it was: the list is moved by however far the line went.
    fun toggle(first: Long, open: Boolean) {
        fun offset() = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == first }?.offset
        val before = offset()
        opened[first] = !open
        if (before == null) return
        scope.launch {
            snapshotFlow { list.layoutInfo }.drop(1).first()
            val after = offset() ?: return@launch
            list.scrollBy((after - before).toFloat())
        }
    }
    LaunchedEffect(holder, current) {
        // A match among folded steps opens them.
        folds[holder]?.let { opened[messages[it.start].seq.toLong()] = true }
        // The list stands on its newest entry, after what is below the messages.
        if (holder >= 0) list.scrollToItem(below + messages.lastIndex - holder)
    }

    if (messages.isEmpty() && below == 0) {
        EmptyState(empty, modifier)
        return
    }
    // Laid out from the bottom, so a reply that is still being
    // written grows upwards and its last line stays in view.
    val newestFirst = messages.asReversed()
    LazyColumn(
        modifier.fillMaxWidth(),
        state = list,
        contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x12),
        reverseLayout = true,
        verticalArrangement = Arrangement.Bottom,
    ) {
        newest()
        itemsIndexed(newestFirst, key = { _, message -> message.seq.toLong() }) { index, message ->
            // The steps of one run stand together as lines of one paragraph.
            val earlier = newestFirst.getOrNull(index + 1)
            val joined = message.isStep && earlier?.isStep == true
            val gap = if (joined || earlier == null) Theme.size.none else Theme.space.x14
            val at = messages.lastIndex - index
            val highlight = query?.let {
                Highlight(it, if (at == holder) current - before else -1)
            }
            val fold = folds[at]
            if (fold == null) {
                Message(message, Modifier.padding(top = gap), highlight) { modifier -> problem(message, modifier, highlight) }
                return@itemsIndexed
            }
            val first = messages[fold.start].seq.toLong()
            val open = opened[first] == true
            // The hairline sits under the summary, or under the last step once open.
            val last = if (open) at == fold.end - 1 else at == fold.start
            Column(Modifier.padding(top = gap)) {
                if (at == fold.start) {
                    FoldLine(fold.summary, fold.failed, open) { toggle(first, open) }
                }
                if (open) Message(message, highlight = highlight) {}
                if (last) Line(Modifier.padding(top = Theme.space.x6))
            }
        }
    }
}

/** Steps of a finished turn, folded into the line [summary]: messages [start] until [end]. */
private class Fold(val start: Int, val end: Int, val summary: String, val failed: Boolean)

/** The fold each message is in, by its index, by the rule every app shows a conversation by. */
private fun folds(messages: List<ChatMessage>, running: Boolean): Map<Int, Fold> {
    val lines = messages.map {
        StepLine(
            said = it.role == ChatRole.USER || it.role == ChatRole.ROUTINE,
            step = it.isStep,
            done = it.done,
            failed = it.failed,
            at = it.at,
        )
    }
    val folds = HashMap<Int, Fold>()
    for (block in chatBlocks(lines, running)) {
        if (block !is ChatBlock.Folded) continue
        val fold = Fold(block.start.toInt(), block.end.toInt(), block.summary, block.failed)
        for (index in fold.start until fold.end) folds[index] = fold
    }
    return folds
}

private val openedSaver = listSaver<SnapshotStateMap<Long, Boolean>, Long>(
    save = { opened -> opened.filterValues { it }.keys.toList() },
    restore = { saved -> SnapshotStateMap<Long, Boolean>().apply { for (seq in saved) put(seq, true) } },
)

/** `Worked · N steps · T ›`: tapping it opens the steps in place, and its `›` turns to `⌄`. */
@Composable
private fun FoldLine(summary: String, failed: Boolean, open: Boolean, onToggle: () -> Unit) {
    val action = stringResource(if (open) R.string.steps_fold else R.string.steps_open)
    val color = if (failed) Theme.colors.danger else Theme.colors.secondary
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClickLabel = action, onClick = onToggle)
            .padding(vertical = Theme.space.x4),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(summary, style = Theme.type.second, color = color)
        Icon(
            painterResource(R.drawable.ic_chevron_down),
            null,
            Modifier.size(Theme.space.x12).rotate(if (open) 0f else -90f),
            tint = color,
        )
    }
}

/** Something the bot did. A line saying that another engine answers from here on has the role, and is not one. */
private val ChatMessage.isStep: Boolean get() = role == ChatRole.ACTION && !engineChanged

/** How many times [query] is in what this message shows. */
private fun ChatMessage.matches(query: String): Int =
    if (role == ChatRole.BOT) markdownMatches(text, query) else occurrences(text, query).size

/** How a problem stands in its conversation. */
private class Standing(
    /** Nothing answered it: the next thing said, if any, is the user's. */
    val open: Boolean,
    /** Another engine or model answers since. */
    val engineChanged: Boolean,
)

/** The standing of every problem message in [messages], by its number. */
private fun standings(messages: List<ChatMessage>): Map<ULong, Standing> {
    val standings = HashMap<ULong, Standing>()
    var engineChanged = false
    // What was said next, leaving out what the bot did on the way.
    var next: ChatRole? = null
    for (message in messages.asReversed()) {
        when {
            message.engineChanged -> engineChanged = true
            message.role == ChatRole.ACTION -> {}
            else -> {
                if (message.role == ChatRole.PROBLEM) {
                    val open = next == null || next == ChatRole.USER || next == ChatRole.ROUTINE
                    standings[message.seq] = Standing(open, engineChanged)
                }
                next = message.role
            }
        }
    }
    return standings
}

private val keyedSaver = listSaver<SnapshotStateMap<String, Long>, String>(
    save = { keyed -> keyed.map { (secret, seq) -> "$seq|$secret" } },
    restore = { saved ->
        SnapshotStateMap<String, Long>().apply {
            for (entry in saved) put(entry.substringAfter('|'), entry.substringBefore('|').toLong())
        }
    },
)

/**
 * One entry of the conversation, with what is searched for in it
 * [highlight]ed. A problem is drawn by [problem], which knows what can be
 * done about it.
 */
@Composable
private fun Message(
    message: ChatMessage,
    modifier: Modifier = Modifier,
    highlight: Highlight? = null,
    problem: @Composable (Modifier) -> Unit,
) {
    when (message.role) {
        ChatRole.USER -> Said(message.text, label = null, modifier, highlight)

        ChatRole.ROUTINE -> Said(message.text, stringResource(R.string.chat_from_routine), modifier, highlight)

        // A long press offers Copy: an answer is often something to copy.
        ChatRole.BOT -> Reply(message.text, modifier, highlight)

        // Written by Miniphant, not done by the bot: the conversation goes on, so it only marks the place.
        ChatRole.ACTION if message.engineChanged -> Text(
            highlighted(AnnotatedString(message.text), highlight),
            modifier.fillMaxWidth(),
            style = Theme.type.label,
            color = Theme.colors.tertiary,
            textAlign = TextAlign.Center,
        )

        ChatRole.ACTION -> Row(
            modifier,
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (!message.done) Spinner()
            Text(
                highlighted(
                    AnnotatedString(
                        if (message.failed) stringResource(R.string.chat_action_failed, message.text) else message.text,
                    ),
                    highlight,
                ),
                style = Theme.type.second,
                color = if (message.failed) Theme.colors.danger else Theme.colors.secondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        ChatRole.PROBLEM -> problem(modifier)
    }
}

/** A reply. A long press offers Copy, which copies it as Markdown. */
@Composable
private fun Reply(text: String, modifier: Modifier, highlight: Highlight?) {
    val context = LocalContext.current
    var offering by remember { mutableStateOf(false) }
    val copy = stringResource(R.string.copy)
    Box(modifier) {
        MarkdownText(
            text,
            Modifier
                .fillMaxWidth()
                .combinedClickable(
                    interactionSource = null,
                    indication = null,
                    onLongClickLabel = copy,
                    onLongClick = { offering = true },
                    onClick = {},
                ),
            highlight = highlight,
        )
        Menu(offering, onDismiss = { offering = false }) {
            MenuItem(copy, onClick = {
                offering = false
                context.getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText(copy, text))
            })
        }
    }
}

/** Something said to the bot, by the user or, with a [label], on their behalf. */
@Composable
private fun Said(text: String, label: String?, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Column(
            Modifier
                .fillMaxWidth(Theme.BUBBLE_SHARE)
                .wrapContentWidth(Alignment.End)
                .clip(RoundedCornerShape(Theme.radius.card))
                .background(Theme.colors.userBubble)
                .padding(horizontal = Theme.space.x14, vertical = Theme.space.x8),
        ) {
            if (label != null) Text(label, style = Theme.type.label, color = Theme.colors.secondary)
            Text(highlighted(AnnotatedString(text), highlight), style = Theme.type.body)
        }
    }
}
