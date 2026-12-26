package dev.miniphant.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import dev.miniphant.app.Answer
import dev.miniphant.app.Asked
import dev.miniphant.app.Labelled
import dev.miniphant.app.Questions
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.heading
import dev.miniphant.app.isPatch
import dev.miniphant.app.labelled
import dev.miniphant.app.ordered
import dev.miniphant.app.said
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

/** How many lines of a command or change a card shows until it is asked for all. */
private const val CODE_LINES = 6

/**
 * What a waiting agent asks, with its answers in the agent's own words: the
 * same on Home and over the composer. An approval has buttons that act at
 * once, the one that allows once first and the refusal last; of a question's
 * answers one is chosen, then sent. [onScreen] leads to the agent's own
 * dialog, the only way for what cannot be read. The hub reads the question
 * again before it presses anything.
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
) {
    val question = asked.question
    val haptics = LocalHapticFeedback.current
    fun give(choice: Choice, text: String? = null) {
        val seen = question?.seen ?: return
        haptics.performHapticFeedback(if (choice.kind == ChoiceKind.DENY) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        commands.send { questions.answer(key, seen, choice, text) }
    }
    val able = enabled && !commands.busy
    Column(modifier, verticalArrangement = Arrangement.spacedBy(if (compact) Theme.space.x10 else Theme.space.x12)) {
        if (question == null || question.choices.isEmpty()) {
            val text = question?.text?.trim().orEmpty()
            Heading(R.drawable.ic_message_circle_question, text.ifEmpty { stringResource(R.string.waiting_for_answer) }, attention = false)
            Changed(asked)
            PillButton(stringResource(R.string.answer_in_screen), onScreen, Modifier.fillMaxWidth(), kind = ButtonKind.Primary, icon = R.drawable.ic_square_terminal)
            return@Column
        }
        val approval = question.kind == QuestionKind.APPROVAL
        if (approval) {
            Heading(R.drawable.ic_shield, question.heading(LocalResources.current), attention = true)
        } else {
            Heading(R.drawable.ic_message_circle_question, question.heading(LocalResources.current), attention = false)
        }
        question.said.takeIf { it.isNotEmpty() }?.let { Text(it, style = Theme.type.step, color = Theme.colors.secondary) }
        question.code?.trim('\n')?.takeIf { it.isNotBlank() }?.let { About(it) }
        Changed(asked)
        // The choice whose own words are being written, by its place.
        var writing by rememberSaveable(question.seen) { mutableStateOf<Int?>(null) }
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

/** How much of the window a question may take over the conversation before it scrolls. */
private const val ASK_SHARE = 0.6f

/** Lets a long question scroll in the place it has over the conversation. */
@Composable
fun AskScrolling(content: @Composable () -> Unit) {
    val most = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * ASK_SHARE).toDp() }
    Box(Modifier.heightIn(max = most).verticalScroll(rememberScrollState())) { content() }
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

/** The command or change it is about, a few lines of it until it is tapped. */
@Composable
private fun About(code: String) {
    var whole by rememberSaveable(code) { mutableStateOf(false) }
    val lines = remember(code) { code.lines() }
    val more = lines.size > CODE_LINES
    val label = stringResource(if (whole) R.string.show_less else R.string.show_all)
    Column(if (more) Modifier.clickable(onClickLabel = label) { whole = !whole } else Modifier) {
        val shown = if (whole) code else lines.take(CODE_LINES).joinToString("\n")
        if (isPatch(code)) Patch(shown) else Well(shown, wraps = true, selectable = whole)
        if (more) {
            Text(label, Modifier.padding(horizontal = Theme.space.x4, vertical = Theme.space.x6), style = Theme.type.label, color = Theme.colors.accent)
        }
    }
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
    val said = when (answer.kind) {
        ChoiceKind.ALLOW -> stringResource(R.string.answered_allowed)
        ChoiceKind.ALLOW_MORE -> stringResource(R.string.answered_allowed_more)
        ChoiceKind.DENY -> stringResource(R.string.answered_refused)
        ChoiceKind.PICK -> answer.label
    }
    Row(
        modifier.semantics { liveRegion = LiveRegionMode.Polite },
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
            listOfNotNull(said, answer.about).joinToString(" · "),
            style = Theme.type.second,
            color = Theme.colors.secondary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
