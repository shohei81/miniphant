package dev.miniphant.app.ui

import android.os.SystemClock
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.round
import dev.miniphant.app.Answer
import dev.miniphant.app.Asked
import dev.miniphant.app.Labelled
import dev.miniphant.app.Questions
import dev.miniphant.app.R
import dev.miniphant.app.Seen
import dev.miniphant.app.SessionKey
import dev.miniphant.app.heading
import dev.miniphant.app.isPatch
import dev.miniphant.app.labelled
import dev.miniphant.app.ordered
import dev.miniphant.app.said
import dev.miniphant.app.spoken
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

/**
 * What a waiting agent asks, with its answers in the agent's own words: the
 * same on Home and over the composer. An approval has buttons that act at
 * once, the one that allows once first and the refusal last; of a question's
 * answers one is chosen, then sent. [onScreen] leads to the agent's own
 * dialog, the only way for what cannot be read. The hub reads the question
 * again before it presses anything. Nothing answers before this very question
 * has stood here for a moment.
 */
@Composable
fun Ask(
    questions: Questions,
    key: SessionKey,
    asked: Asked,
    commands: Commands,
    onScreen: () -> Unit,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    /** Stands a little closer, among other things on Home. */
    compact: Boolean = false,
    /** How long it has been on show; kept by a [list] that lets go of its cards when they are scrolled away. */
    stood: Seen = remember { Seen() },
    /** What the user scrolls the card with. */
    list: LazyListState? = null,
) {
    val question = asked.question
    val haptics = LocalHapticFeedback.current
    val view = LocalView.current
    val resources = LocalResources.current
    // The choice whose own words are being written, by its place.
    var writing by rememberSaveable(question?.seen) { mutableStateOf<Int?>(null) }
    val inSight = LocalWindowInfo.current.isWindowFocused && !LocalLocked.current
    val shown = Triple(key, asked, writing).takeIf { inSight }
    // Counts how often it was put elsewhere by something else than the user.
    var moved by remember { mutableIntStateOf(0) }
    val scrolls = remember(list) { UserScroll(list) }
    LaunchedEffect(scrolls) { scrolls.follow() }
    val standing = modifier.onGloballyPositioned {
        if (stood.stands(it.positionInWindow().round() to it.size, scrolls.now)) moved++
    }
    stood.shows(shown)
    var ready by remember(stood, shown, moved) { mutableStateOf(stood.left == 0L) }
    LaunchedEffect(stood, shown, moved) {
        while (true) {
            val left = stood.left ?: return@LaunchedEffect
            if (left == 0L) break
            delay(left)
        }
        ready = true
    }
    fun give(choice: Choice, text: String? = null) {
        val seen = question?.seen ?: return
        // It may have moved since it was drawn.
        if (stood.left != 0L) return
        haptics.performHapticFeedback(if (choice.kind == ChoiceKind.DENY) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        commands.send {
            if (questions.answer(key, seen, choice, text) != null) return@send
            questions.answered.value[key]?.lastOrNull()?.let { view.say(it.spoken(resources)) }
        }
    }
    val able = enabled && !commands.busy && ready
    val gap = if (compact) Theme.space.x10 else Theme.space.x12
    if (question == null || question.choices.isEmpty()) {
        val text = question?.text?.trim().orEmpty()
        Held(
            asked,
            gap,
            modifier,
            about = {
                Heading(R.drawable.ic_message_circle_question, text.ifEmpty { stringResource(R.string.waiting_for_answer) }, attention = false)
                Changed(asked)
            },
        ) {
            PillButton(stringResource(R.string.answer_in_screen), onScreen, Modifier.fillMaxWidth(), kind = ButtonKind.Primary, icon = R.drawable.ic_square_terminal)
        }
        return
    }
    val approval = question.kind == QuestionKind.APPROVAL
    val code = question.code?.trim('\n')?.takeIf { it.isNotBlank() }
    // Where the command begins, under what stands over it.
    var above by remember(question.seen) { mutableIntStateOf(0) }
    val lines = LocalDensity.current.run { (Theme.type.code.lineHeight.toPx() * COMMAND_LINES + Theme.space.x10.toPx()).toInt() }
    Held(
        question.seen,
        gap,
        standing,
        command = if (code == null) 0 else above + lines,
        about = {
            Heading(
                if (approval) R.drawable.ic_shield else R.drawable.ic_message_circle_question,
                question.heading(LocalResources.current),
                attention = approval,
            )
            if (question.cut) ShowAll(onScreen)
            question.said.takeIf { it.isNotEmpty() }?.let { Text(it, style = Theme.type.step, color = Theme.colors.secondary) }
            code?.let {
                Box(Modifier.onPlaced { place -> above = place.positionInParent().y.toInt() }) {
                    if (isPatch(it)) Patch(it) else Well(it, wraps = true)
                }
            }
            Changed(asked)
        },
    ) {
        val written = writing?.let(question.choices::getOrNull)
        when {
            written != null -> OwnWords(able, optional = written.kind == ChoiceKind.DENY, onBack = { writing = null }) { give(written, it) }
            approval -> Column(verticalArrangement = Arrangement.spacedBy(if (compact) Theme.space.x6 else Theme.space.x8)) {
                for (choice in question.ordered) {
                    Decision(choice, able, if (compact) Theme.size.buttonCard else Theme.size.button) { if (choice.writes) writing = question.choices.indexOf(choice) else give(choice) }
                }
            }
            else -> Options(question, able, onWrite = { writing = it }, onAnswer = { give(it) })
        }
    }
}

/** Whether the user scrolls [list] now. The last of it is drawn only once that has ended. */
private class UserScroll(private val list: LazyListState?) {
    private var known = false
    private var ended = 0L

    val now: Boolean
        get() = list != null && (known || list.isScrollInProgress || SystemClock.uptimeMillis() - ended < DRAWN_MILLIS)

    suspend fun follow() {
        snapshotFlow { list?.isScrollInProgress == true }.collect {
            if (known && !it) ended = SystemClock.uptimeMillis()
            known = it
        }
    }
}

/** Within this the end of a scroll is drawn. */
private const val DRAWN_MILLIS = 100L

/** How much of the window a question may take. */
private const val ASK_SHARE = 0.6f

/** How much of that the answers may take from what they are about. */
private const val ANSWERS_SHARE = 0.45f

/** So many lines of a command are always on show, at any size of the text. */
private const val COMMAND_LINES = 3

/**
 * How high the answers may be under what they are about, which is [about] high
 * and shows enough of its command at [command]; null where [room] has no place
 * for that and [one] answer: then both scroll as one.
 */
internal fun answersRoom(room: Int, about: Int, command: Int, one: Int): Int? {
    if (command > 0 && command + one > room) return null
    // The answers scroll before the command shrinks further.
    return maxOf(room - about, minOf((room * ANSWERS_SHARE).toInt(), room - command))
}

/**
 * What is asked [about] over its [answers], neither ever cut: where both have
 * no room, each scrolls in its own part and says that there is more, so that
 * the answers stay on show. A window too low for two parts scrolls them as one.
 * Something else [asked] begins at its top. [command]: how high the upper part
 * has to be to show some of the command, without the offer of more over its
 * end.
 */
@Composable
private fun Held(asked: Any?, gap: Dp, modifier: Modifier, command: Int = 0, about: @Composable () -> Unit, answers: @Composable () -> Unit) {
    val density = LocalDensity.current
    val most = with(density) { (LocalWindowInfo.current.containerSize.height * ASK_SHARE).toDp() }
    val more = with(density) { (Theme.type.label.lineHeight.toPx() + Theme.space.x12.toPx()).toInt() }
    val need = if (command == 0) 0 else command + more
    val one = with(density) { maxOf(Theme.size.button.roundToPx(), Theme.type.body.lineHeight.roundToPx()) } + more
    val low = answersRoom(with(density) { (most - gap).roundToPx() }, about = need, command = need, one = one) == null
    if (most < Theme.size.askParts || low) {
        Scrolls(asked, gap, modifier.heightIn(max = most)) {
            about()
            answers()
        }
        return
    }
    Layout(
        {
            Scrolls(asked, gap, content = about)
            Scrolls(asked, gap, content = answers)
        },
        modifier,
    ) { (above, below), constraints ->
        val between = gap.roundToPx()
        val room = (minOf(constraints.maxHeight, most.roundToPx()) - between).coerceAtLeast(0)
        val spare = answersRoom(room, above.maxIntrinsicHeight(constraints.maxWidth), need, one)
        val low = below.measure(Constraints(constraints.maxWidth, constraints.maxWidth, 0, spare ?: one.coerceAtMost(room)))
        val high = above.measure(Constraints(constraints.maxWidth, constraints.maxWidth, 0, (room - low.height).coerceAtLeast(0)))
        layout(constraints.maxWidth, high.height + between + low.height) {
            high.place(0, 0)
            low.place(0, high.height + between)
        }
    }
}

/** Scrolls what has no room, with a button at its foot as long as there is more below. */
@Composable
private fun Scrolls(asked: Any?, gap: Dp, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val state = remember(asked) { ScrollState(0) }
    val scope = rememberCoroutineScope()
    val more = stringResource(R.string.more_below)
    Box(modifier) {
        Column(Modifier.fillMaxWidth().verticalScroll(state), verticalArrangement = Arrangement.spacedBy(gap)) { content() }
        if (state.canScrollForward) {
            Row(
                Modifier
                    .align(Alignment.BottomCenter)
                    .clip(Round)
                    .background(Theme.colors.raised)
                    .border(Theme.size.line, Theme.colors.line, Round)
                    .clickable(role = Role.Button) { scope.launch { state.animateScrollBy(state.viewportSize * PAGE) } }
                    .padding(horizontal = Theme.space.x12, vertical = Theme.space.x6),
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_chevron_down), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.accent)
                Text(more, style = Theme.type.label, color = Theme.colors.accent)
            }
        }
    }
}

/** How far a tap goes on, of what is on show: some of it stays to read on from. */
private const val PAGE = 0.7f

/** Offers the rest of what is asked, which stands on the agent's own screen. */
@Composable
private fun ShowAll(onScreen: () -> Unit) {
    Text(stringResource(R.string.show_all_of_it), style = Theme.type.step.copy(fontWeight = FontWeight.SemiBold))
    PillButton(stringResource(R.string.show_all), onScreen, Modifier.fillMaxWidth(), small = true, icon = R.drawable.ic_square_terminal)
}

@Composable
private fun Heading(icon: Int, title: String, attention: Boolean) {
    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        Icon(
            painterResource(icon),
            null,
            Modifier.padding(top = Theme.space.x2).size(Theme.size.rowIcon),
            tint = if (attention) Theme.colors.attention else Theme.colors.secondary,
        )
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Theme.type.barTitle)
    }
}

/** That the question changed under the user's answer. */
@Composable
private fun Changed(asked: Asked) {
    val note = asked.note ?: return
    Text(
        stringResource(note),
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        style = Theme.type.label,
        color = Theme.colors.secondary,
    )
}

/** A choice of an approval, in the agent's words and as wide as the card. */
@Composable
private fun Decision(choice: Choice, enabled: Boolean, height: Dp, onClick: () -> Unit) {
    PillButton(
        choice.labelled().label,
        onClick,
        Modifier.fillMaxWidth(),
        kind = when (choice.kind) {
            ChoiceKind.ALLOW -> ButtonKind.Primary
            ChoiceKind.DENY -> ButtonKind.Danger
            else -> ButtonKind.Default
        },
        enabled = enabled,
        height = height,
    )
}

/** The answers to a question. One is chosen, at first the one the agent recommends, and sent with the button under them. */
@Composable
private fun Options(question: Question, enabled: Boolean, onWrite: (Int) -> Unit, onAnswer: (Choice) -> Unit) {
    val shown = remember(question.seen) { question.choices.map { it.labelled() } }
    var chosen by rememberSaveable(question.seen) {
        mutableIntStateOf(shown.indexOfFirst { it.recommended }.takeIf { it >= 0 && !question.choices[it].writes } ?: -1)
    }
    val haptics = LocalHapticFeedback.current
    Column(Modifier.selectableGroup()) {
        for ((at, choice) in question.choices.withIndex()) {
            Option(shown[at], choice.writes, chosen == at, enabled) {
                haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                if (choice.writes) onWrite(at) else chosen = at
            }
        }
    }
    PillButton(
        stringResource(R.string.answer),
        onClick = { question.choices.getOrNull(chosen)?.let(onAnswer) },
        Modifier.fillMaxWidth(),
        kind = ButtonKind.Primary,
        enabled = enabled && chosen >= 0,
    )
}

/** An answer to a question: a radio mark, what the agent calls it, and what explains it; a pencil for one in own words. */
@Composable
private fun Option(choice: Labelled, writes: Boolean, chosen: Boolean, enabled: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(FieldShape)
            .selectable(chosen, enabled = enabled, role = if (writes) Role.Button else Role.RadioButton, onClick = onClick)
            .alpha(if (enabled) 1f else Theme.DIMMED)
            .heightIn(min = Theme.size.button)
            .padding(vertical = Theme.space.x12),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
    ) {
        if (writes) {
            Icon(painterResource(R.drawable.ic_pencil), null, Modifier.padding(top = Theme.space.x2).size(Theme.size.rowIcon), tint = Theme.colors.secondary)
        } else {
            Radio(chosen, Modifier.padding(top = Theme.space.x2))
        }
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (writes && choice.label.isBlank()) stringResource(R.string.other_answer) else choice.label,
                    Modifier.weight(1f, fill = false),
                    style = Theme.type.body,
                )
                if (choice.recommended) Tag(stringResource(R.string.recommended))
            }
            choice.detail?.let { Text(it, style = Theme.type.second, color = Theme.colors.secondary) }
        }
    }
}

/** The mark of one of several to choose from. */
@Composable
private fun Radio(chosen: Boolean, modifier: Modifier = Modifier) {
    val ring = if (chosen) Theme.space.x6 else Theme.size.spinnerStroke
    Box(modifier.size(Theme.size.rowIcon).border(ring, if (chosen) Theme.colors.accent else Theme.colors.tertiary, CircleShape))
}

/** A word about something, quiet on a fill. */
@Composable
fun Tag(text: String) {
    Text(
        text,
        Modifier
            .clip(RoundedCornerShape(Theme.radius.small))
            .background(Theme.colors.fill)
            .padding(horizontal = Theme.space.x6, vertical = Theme.space.x2),
        style = Theme.type.caption,
        color = Theme.colors.secondary,
        maxLines = 1,
    )
}

/** Where the user's own answer is written, in place of the ones to choose from. An [optional] one may stay empty. */
@Composable
private fun OwnWords(enabled: Boolean, optional: Boolean, onBack: () -> Unit, onSend: (String) -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    PlainField(
        text,
        { text = it },
        stringResource(R.string.own_answer_hint),
        Modifier.fillMaxWidth().focusRequester(focus),
        minHeight = Theme.size.ownWords,
        singleLine = false,
    )
    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        PillButton(stringResource(R.string.back_to_answers), onBack, Modifier.weight(1f))
        PillButton(
            stringResource(R.string.answer),
            { onSend(text.trim()) },
            Modifier.widthIn(min = Theme.size.sendWords),
            kind = ButtonKind.Primary,
            enabled = enabled && (optional || text.isNotBlank()),
        )
    }
}

/** What was answered, in one quiet line where the card was. */
@Composable
fun AnsweredLine(answer: Answer, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val spoken = answer.spoken(resources)
    Row(
        modifier.clearAndSetSemantics { contentDescription = spoken },
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            painterResource(if (answer.approval) R.drawable.ic_shield else R.drawable.ic_message_circle_question),
            null,
            Modifier.size(Theme.size.smallIcon),
            tint = Theme.colors.tertiary,
        )
        Text(
            listOfNotNull(answer.said(resources), answer.about).joinToString(" · "),
            style = Theme.type.second,
            color = Theme.colors.secondary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
