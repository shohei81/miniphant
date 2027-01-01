package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.contextmenu.builder.item
import androidx.compose.foundation.text.contextmenu.modifier.appendTextContextMenuComponents
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import dev.miniphant.app.Answer
import dev.miniphant.app.Attachment
import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Outgoing
import dev.miniphant.app.R
import dev.miniphant.app.isPicture
import java.util.IdentityHashMap
import kotlin.math.abs
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.ChatBlock
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.MessageFile
import uniffi.mphant_ffi.StepLine
import uniffi.mphant_ffi.chatBlocks
import uniffi.mphant_ffi.stepsSummary

/**
 * A conversation, newest at the bottom: what was said, what was done, what
 * the user [answered] here, and below the newest message the [below] entries
 * [newest] adds, such as what the agent does now. While the user follows it,
 * it moves along with what is added and with [moved]; further up it is left
 * alone, until something is [sent]: how often that was. [search] looks
 * through the messages. Steps that are done fold into one line unless
 * [stepsOpen]; [onStep] shows all of one.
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
    sent: Int = 0,
    running: Boolean = false,
    /** The step the agent waits for an answer about. */
    asked: ChatMessage? = null,
    stepsOpen: Boolean = false,
    answered: List<Answer> = emptyList(),
    onStep: (ChatMessage) -> Unit = {},
    newest: LazyListScope.() -> Unit = {},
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
    // The message a long press selected in. Its text stays under the finger from
    // then on, also when the agent goes on. A selection ends by itself only with
    // a tap in its own message: with one elsewhere, and once it is out of sight,
    // it is ended here, or what it offers would stand over other text.
    var held by remember { mutableStateOf<Any?>(null) }
    val focus = LocalFocusManager.current
    LaunchedEffect(held) {
        val message = held ?: return@LaunchedEffect
        snapshotFlow { list.layoutInfo.visibleItemsInfo.none { it.key == message } }.first { it }
        focus.clearFocus()
        held = null
    }
    // What is under the messages would hold the list at its end: it is told where
    // the message stands before it is laid out with what is new.
    DisposableEffect(messages.lastOrNull()?.seq, below) {
        val item = held?.let { message -> list.layoutInfo.visibleItemsInfo.find { it.key == message } }
        val at = messages.indexOfLast { it.seq.toLong() == held }
        if (item != null && at >= 0 && !list.isScrollInProgress) list.requestScrollToItem(below + messages.lastIndex - at, -item.offset)
        onDispose {}
    }
    val query = search.looking
    LaunchedEffect(messages.lastOrNull(), below, moved) {
        // A finger on it may be leading away from the end.
        if (following && query == null && !list.isScrollInProgress) list.scrollToItem(0)
    }
    // The message arrives here only after it was sent, so the list has to follow from then on.
    val sentBefore = remember { sent }
    LaunchedEffect(sent) {
        if (sent == sentBefore) return@LaunchedEffect
        following = true
        list.scrollToItem(0)
    }

    // How many matches each message has, oldest first, and so where the current one is.
    val words = remember(query == null) { Words() }
    val counts = remember(messages, query) { if (query == null) emptyList() else words.matches(messages, query) }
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
    // Steps that are done fold into one line; those turned the other way than [stepsOpen], by their first step.
    val japanese = isJapanese()
    val folded = remember(running, japanese) { Ref<Pair<List<ChatMessage>, Map<Int, Fold>>>() }
    val folds = remember(messages, folded) {
        // An answer grows several times a second, and says nothing new about the steps.
        val folds = folded.value?.takeIf { (before, _) -> onlyWordsGrew(before, messages) }?.second ?: folds(messages, running, japanese)
        folded.value = messages to folds
        folds
    }
    val answers = remember(messages, answered, folds) { answersAfter(messages, answered, folds) }
    val opened = rememberSaveable(stepsOpen, saver = openedSaver) { mutableStateMapOf() }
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
        folds[holder]?.takeIf { it.folds }?.let { opened[messages[it.start].seq.toLong()] = true }
        // The list stands on its newest entry, after what is below the messages.
        if (holder >= 0) {
            list.scrollToItem(below + messages.lastIndex - holder)
            following = !list.canScrollBackward
        }
    }

    if (messages.isEmpty() && below == 0) {
        EmptyState(empty, modifier)
        return
    }
    // Laid out from the bottom, so a reply that is still being
    // written grows upwards and its last line stays in view.
    val newestFirst = messages.asReversed()
    LazyColumn(
        modifier.fillMaxWidth().pointerInput(list) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val long = awaitLongPressOrCancellation(down.id)
                // Else it is up again, or scrolls.
                val tapped = long == null && currentEvent.changes.none { it.pressed }
                if (long != null) {
                    following = false
                    held = list.keyAt(size.height - down.position.y)
                } else if (tapped && held != null) {
                    if (list.keyAt(size.height - down.position.y) != held) focus.clearFocus()
                    held = null
                    following = !list.canScrollBackward
                }
            }
        },
        state = list,
        contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x12),
        reverseLayout = true,
        verticalArrangement = Arrangement.Bottom,
    ) {
        newest()
        itemsIndexed(newestFirst, key = { _, message -> message.seq.toLong() }) { index, message ->
            // The steps of one run stand together as one timeline.
            val earlier = newestFirst.getOrNull(index + 1)
            val at = messages.lastIndex - index
            val joined = message.isStep && earlier?.isStep == true && at - 1 !in answers
            val gap = if (joined || earlier == null) Theme.size.none else Theme.space.x14
            val highlight = query?.let {
                Highlight(it, if (at == holder) current - before else -1)
            }
            val fold = folds[at]
            val grows = remember { message.role == ChatRole.AGENT && !message.done }
            Column((if (grows) Modifier.clipToBounds().then(GrowsDown(list, below + index, stays = held != null)) else Modifier).padding(top = gap)) {
                if (fold == null) {
                    Message(message, highlight = highlight)
                } else {
                    val first = messages[fold.start].seq.toLong()
                    val open = !fold.folds || (opened[first] ?: stepsOpen)
                    if (at == fold.start && fold.folds) FoldLine(fold.summary, open) { toggle(first, open) }
                    if (open) StepRow(message, waits = message.seq == asked?.seq, onOpen = { onStep(message) }, highlight = highlight)
                }
                for (answer in answers[at].orEmpty()) AnsweredLine(answer, Modifier.padding(top = Theme.space.x14))
            }
        }
    }
}

/** What stands [up] from the lower end of a list that is laid out from there. */
private fun LazyListState.keyAt(up: Float): Any? {
    val at = layoutInfo.viewportStartOffset + up
    return layoutInfo.visibleItemsInfo.find { at >= it.offset && at < it.offset + it.size }?.key
}

/** Whether [now] differs from [before] only in the words of messages. */
private fun onlyWordsGrew(before: List<ChatMessage>, now: List<ChatMessage>): Boolean =
    before.size == now.size && before.indices.all { index ->
        val one = before[index]
        val other = now[index]
        one === other || (!one.isStep && one.role == other.role && one.seq == other.seq && one.done == other.done && one.failed == other.failed && one.at == other.at)
    }

/** Where the lines of what was answered stand: after the last message that was there by then, or after the steps it is among. */
private fun answersAfter(messages: List<ChatMessage>, answered: List<Answer>, folds: Map<Int, Fold>): Map<Int, List<Answer>> =
    answered.groupBy { answer ->
        // What came within the same second came because of it.
        val at = messages.indexOfLast { it.at < answer.at }
        folds[at]?.takeIf { it.folds }?.let { it.end - 1 } ?: at
    }

/** Steps in a row, messages [start] until [end]; those that are done [folds] into the line [summary]. */
private class Fold(val start: Int, val end: Int, val folds: Boolean, val summary: String)

/** The run of steps each message is in, by its index, by the rule every app shows a conversation by. */
private fun folds(messages: List<ChatMessage>, running: Boolean, japanese: Boolean): Map<Int, Fold> {
    val lines = messages.map { StepLine(role = it.role, done = it.done, failed = it.failed, at = it.at) }
    val folds = HashMap<Int, Fold>()
    for (block in chatBlocks(lines, running)) {
        val fold = when (block) {
            is ChatBlock.Message -> continue
            is ChatBlock.Steps -> Fold(block.start.toInt(), block.end.toInt(), folds = false, summary = "")
            is ChatBlock.Folded -> {
                val steps = messages.subList(block.start.toInt(), block.end.toInt())
                Fold(block.start.toInt(), block.end.toInt(), folds = true, stepsSummary(steps, block.seconds * 1000u, japanese))
            }
        }
        for (index in fold.start until fold.end) folds[index] = fold
    }
    return folds
}

private val openedSaver = listSaver<SnapshotStateMap<Long, Boolean>, Long>(
    // The step's number, negative for those folded by hand. Numbers start at 0, so each is moved by one.
    save = { opened -> opened.map { (seq, open) -> if (open) seq + 1 else -(seq + 1) } },
    restore = { saved -> SnapshotStateMap<Long, Boolean>().apply { for (kept in saved) put(abs(kept) - 1, kept > 0) } },
)

/** What a turn's steps did, in one line: `Read 2 files, ran 3 commands · 18 s`. Tapping it opens the steps in place. */
@Composable
private fun FoldLine(summary: String, open: Boolean, onToggle: () -> Unit) {
    val action = stringResource(if (open) R.string.steps_fold else R.string.steps_open)
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClickLabel = action, onClick = onToggle)
            .padding(vertical = Theme.space.x4),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(summary, Modifier.weight(1f, fill = false), style = Theme.type.second, color = Theme.colors.secondary)
        Icon(
            painterResource(if (open) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right),
            null,
            Modifier.size(Theme.size.smallIcon),
            tint = Theme.colors.tertiary,
        )
    }
}

/** Something the agent did. */
private val ChatMessage.isStep: Boolean get() = role == ChatRole.ACTION

/**
 * What the messages of a conversation show, for a search to look through.
 * Reading a reply with [parse] takes far longer than looking through it, so
 * each is read once: one that grew is another message, the rest stay the same.
 */
class Words(private val parse: (String) -> List<Block> = ::parsed) {
    private var read = IdentityHashMap<ChatMessage, List<String>>()

    /** How many times [query] is in each of [messages]. */
    fun matches(messages: List<ChatMessage>, query: String): List<Int> {
        val before = read
        read = IdentityHashMap(messages.size)
        return messages.map { message ->
            val words = before[message] ?: when (message.role) {
                ChatRole.AGENT -> wordsOf(parse(message.text))
                ChatRole.ACTION -> listOf(message.said)
                else -> listOf(message.text)
            }
            read[message] = words
            words.sumOf { occurrences(it, query).size }
        }
    }
}

/** One entry of the conversation, with what is searched for in it [highlight]ed. */
@Composable
private fun Message(message: ChatMessage, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    when (message.role) {
        ChatRole.USER -> Said(message, modifier, highlight)

        // A long press offers Copy: an answer is often something to copy.
        ChatRole.AGENT -> Reply(message.text, modifier, highlight)

        // Steps are rows of a timeline: [StepRow].
        ChatRole.ACTION -> {}

        ChatRole.PROBLEM -> Text(
            highlighted(AnnotatedString(message.text), highlight),
            modifier.fillMaxWidth(),
            style = Theme.type.body,
            color = Theme.colors.danger,
        )

        ChatRole.STOPPED -> Text(
            stringResource(R.string.chat_stopped),
            modifier.fillMaxWidth(),
            style = Theme.type.label,
            color = Theme.colors.tertiary,
            textAlign = TextAlign.Center,
        )
    }
}

/** A reply. A long press selects in it, and what it offers then can copy all of it, as Markdown. */
@Composable
private fun Reply(text: String, modifier: Modifier, highlight: Highlight?) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val copy = stringResource(R.string.copy)
    val all = stringResource(R.string.copy_reply)
    val source by rememberUpdatedState(text)
    Box(
        modifier.appendTextContextMenuComponents {
            item(key = CopyReply, label = all) {
                context.copy(all, source)
                close()
                focus.clearFocus()
            }
        },
    ) {
        Selectable {
            MarkdownText(
                text,
                Modifier.fillMaxWidth(),
                highlight = highlight,
                first = Modifier.semantics {
                    customActions = listOf(
                        CustomAccessibilityAction(copy) {
                            context.copy(copy, source)
                            true
                        },
                    )
                },
            )
        }
    }
}

private object CopyReply

/** Something the user said, under what they sent along with it. */
@Composable
private fun Said(message: ChatMessage, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    Column(
        modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x6),
        horizontalAlignment = Alignment.End,
    ) {
        if (message.files.isNotEmpty()) SentTiles(message.files, Modifier.fillMaxWidth())
        if (message.text.isNotEmpty()) Bubble(highlighted(linked(AnnotatedString(message.text)), highlight))
    }
}

@Composable
private fun Bubble(text: AnnotatedString) {
    val spoken = stringResource(R.string.you_said, text.text)
    Box(
        Modifier
            .fillMaxWidth(Theme.BUBBLE_SHARE)
            .wrapContentWidth(Alignment.End)
            .clip(RoundedCornerShape(Theme.radius.panel))
            .background(Theme.colors.bubble)
            .padding(horizontal = Theme.space.x14, vertical = Theme.space.x10),
    ) {
        SelectionContainer { LinkText(text, Modifier.semantics { contentDescription = spoken }, style = Theme.type.body) }
    }
}

/** Something the user sent that the conversation does not have yet. While it waits for the machine it says so, and [onTakeBack] puts it back into the field. */
@Composable
fun OnItsWay(sent: Outgoing, onTakeBack: (() -> Unit)?) {
    val files = remember(sent.files) {
        sent.files.mapNotNull { file ->
            (file.state as? Attachment.State.There)?.let { MessageFile(file.name, it.path, isPicture(file.name), file.size?.toULong()) }
        }
    }
    Column(
        Modifier.fillMaxWidth().padding(top = Theme.space.x14),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x6),
        horizontalAlignment = Alignment.End,
    ) {
        if (files.isNotEmpty()) SentTiles(files, Modifier.fillMaxWidth())
        if (sent.text.isNotEmpty()) Bubble(AnnotatedString(sent.text))
        if (onTakeBack == null) return@Column
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x4), verticalAlignment = Alignment.CenterVertically) {
            Icon(painterResource(R.drawable.ic_clock), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
            Text(stringResource(R.string.sends_once_connected), style = Theme.type.label, color = Theme.colors.secondary)
            IconAction(R.drawable.ic_undo_2, stringResource(R.string.take_back), onTakeBack, tint = Theme.colors.secondary, small = true)
        }
    }
}
