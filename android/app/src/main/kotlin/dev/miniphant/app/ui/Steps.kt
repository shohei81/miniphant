package dev.miniphant.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.language
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.StepDetail
import uniffi.mphant_ffi.StepKind
import uniffi.mphant_ffi.durationText

/** Whether the app speaks Japanese, for the words the client core writes. */
@Composable
fun isJapanese(): Boolean = LocalConfiguration.current.locales[0].language == "ja"

/** What the step did in a word or two, and what with. */
val ChatMessage.did: String get() = step?.title?.ifBlank { null } ?: text
private val ChatMessage.target: String? get() = step?.target?.lineSequence()?.firstOrNull()?.trim()?.ifEmpty { null }

/** What a search looks through in a step. */
val ChatMessage.said: String get() = listOfNotNull(did, target).joinToString(" ")

/**
 * How long a step that runs has been at it, second by second. The clocks of
 * the machine and the phone may differ, so it is at least as long as the step
 * has been in view.
 */
@Composable
fun rememberElapsed(message: ChatMessage): Long {
    var elapsed by remember(message.seq) { mutableLongStateOf(0) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(message.seq) {
        val seen = SystemClock.elapsedRealtime()
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                elapsed = maxOf(System.currentTimeMillis() - message.at * 1000, SystemClock.elapsedRealtime() - seen)
                delay(1000)
            }
        }
    }
    return elapsed
}

/**
 * A step in the timeline of its turn: the icon of its kind, what it did, what
 * with, and at the right what came of it: lines, or the time it took. While
 * it runs, a spinner stands in the icon's place; one that [waits] for the
 * user's answer does not run. The line at the left goes through all steps of a
 * turn.
 */
@Composable
fun StepRow(message: ChatMessage, waits: Boolean, onOpen: () -> Unit, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    val colors = Theme.colors
    val failed = message.failed
    val line = colors.line
    Row(
        modifier
            .fillMaxWidth()
            .drawBehind {
                val x = Theme.space.x8.toPx()
                drawLine(line, Offset(x, 0f), Offset(x, size.height), strokeWidth = 1f)
            }
            .padding(start = Theme.space.x16)
            .clip(Control)
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.step_show), onClick = onOpen)
            .heightIn(min = Theme.size.step)
            .padding(horizontal = Theme.space.x8, vertical = Theme.space.x4),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (message.done || waits) {
            Icon(
                painterResource(iconOfStep(message.step?.kind ?: StepKind.TOOL)),
                null,
                Modifier.size(Theme.size.stepIcon),
                tint = if (failed) colors.danger else colors.secondary,
            )
        } else {
            Box(Modifier.size(Theme.size.stepIcon), contentAlignment = Alignment.Center) { Spinner() }
        }
        val target = message.target
        val words = buildAnnotatedString {
            withStyle(SpanStyle(color = if (failed) colors.danger else colors.ink)) { append(message.did) }
            if (target != null) {
                append("  ")
                withStyle(Theme.type.code.toSpanStyle().copy(color = colors.secondary)) { append(target) }
            }
        }
        Text(
            highlighted(words, highlight),
            Modifier.weight(1f),
            style = Theme.type.step,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (!waits) StepResult(message)
    }
}

/**
 * The messages with no step that seems to run and cannot: one that was
 * stopped, or whose session ended, never says that it is over. With the agent
 * [atRest] none runs, and else none from before the user's last message.
 */
fun List<ChatMessage>.settled(atRest: Boolean): List<ChatMessage> {
    val turn = if (atRest) size else indexOfLast { it.role == ChatRole.USER }
    fun over(at: Int, message: ChatMessage) = at < turn && message.role == ChatRole.ACTION && !message.done
    if (withIndex().none { (at, message) -> over(at, message) }) return this
    return mapIndexed { at, message -> if (over(at, message)) message.copy(done = true) else message }
}

/** The step an agent asks about, while its session is [blocked] by that. */
fun List<ChatMessage>.askedAbout(blocked: Boolean): ChatMessage? = if (blocked) findLast { it.step != null && !it.done } else null

/** What stands at the end of a step's line. */
@Composable
private fun StepResult(message: ChatMessage) {
    val step = message.step
    val added = step?.added?.toInt() ?: 0
    val removed = step?.removed?.toInt() ?: 0
    when {
        !message.done -> StepNote(durationText(rememberElapsed(message).toULong(), isJapanese()))
        message.failed -> StepNote(
            listOfNotNull(stringResource(R.string.step_failed), step?.tookMs?.let { durationText(it, isJapanese()) }).joinToString(" · "),
            Theme.colors.danger,
        )
        added > 0 || removed > 0 -> Counts(added, removed)
        else -> step?.tookMs?.let { StepNote(durationText(it, isJapanese())) }
    }
}

@Composable
private fun StepNote(text: String, color: Color = Theme.colors.tertiary) {
    Text(text, style = Theme.type.label, color = color, maxLines = 1)
}

/** `+N −N`, of a step, a file, a working tree. */
@Composable
fun Counts(added: Int, removed: Int, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
        if (added > 0 || removed == 0) Text("+$added", style = Theme.type.label, color = Theme.colors.added, maxLines = 1)
        if (removed > 0 || added == 0) Text("−$removed", style = Theme.type.label, color = Theme.colors.removed, maxLines = 1)
    }
}

/**
 * All of a step of the conversation [key], a session's or a subagent's: what
 * went in, what came out, when it ran and how long, and the subagents of
 * [session] it started, each of which opens with [onSubagent].
 */
@Composable
fun StepSheet(
    hubs: HubRepository,
    key: SessionKey,
    message: ChatMessage,
    waits: Boolean,
    session: SessionOf,
    onSubagent: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var detail by remember(key, message.seq) { mutableStateOf<StepDetail?>(null) }
    var problem by remember(key, message.seq) { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, message.seq, message.done) {
        suspend fun ask() {
            try {
                detail = hubs.stepDetail(key, message.seq)
                problem = null
            } catch (e: HubException) {
                problem = e.message
            }
        }
        if (message.done) return@LaunchedEffect ask()
        // One that still runs is asked again for what it has written so far.
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                ask()
                delay(DETAIL_MILLIS)
            }
        }
    }
    val kind = message.step?.kind ?: StepKind.TOOL
    val context = LocalContext.current
    LowerSheet(onDismiss) {
        val shown = detail
        SheetTitle(
            message.did,
            leading = {
                Icon(
                    painterResource(iconOfStep(kind)),
                    null,
                    Modifier.size(Theme.size.rowIcon),
                    tint = if (message.failed) Theme.colors.danger else Theme.colors.secondary,
                )
            },
        ) {
            if (shown != null) {
                IconAction(
                    R.drawable.ic_share,
                    stringResource(R.string.share),
                    onClick = { context.share(listOfNotNull(shown.input, shown.output).joinToString("\n\n")) },
                    tint = Theme.colors.secondary,
                )
            }
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary)
        }
        Column(
            Modifier
                .weight(1f, fill = false)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Theme.space.x16)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            StepFacts(message, waits)
            val started = message.step?.subagents.orEmpty()
            if (started.isNotEmpty()) {
                StartedSubagents(rememberSubagents(hubs, session), started) {
                    onDismiss()
                    onSubagent(it)
                }
            }
            when {
                shown != null -> {
                    if (shown.input.isNotBlank()) {
                        val name = when (kind) {
                            StepKind.RUN -> R.string.step_command
                            StepKind.EDIT -> R.string.step_change
                            else -> R.string.step_input
                        }
                        StepText(stringResource(name), shown.input, patch = kind == StepKind.EDIT)
                    }
                    val output = shown.output
                    when {
                        !output.isNullOrBlank() -> {
                            StepText(stringResource(R.string.step_output), output)
                            if (shown.cut) Text(stringResource(R.string.step_cut), style = Theme.type.label, color = Theme.colors.tertiary)
                        }
                        waits -> {}
                        !message.done -> Loading(stringResource(R.string.step_running), rail = Theme.size.none)
                        kind == StepKind.RUN -> Text(stringResource(R.string.step_no_output), style = Theme.type.second, color = Theme.colors.secondary)
                    }
                }
                problem != null -> Problem(problem.orEmpty(), rail = Theme.size.none)
                else -> Loading(stringResource(R.string.reading_step), rail = Theme.size.none)
            }
            Spacer(Modifier.height(Theme.space.x4))
        }
    }
}

/** What came of a step, how long it took and when it began, in one line. */
@Composable
private fun StepFacts(message: ChatMessage, waits: Boolean) {
    val japanese = isJapanese()
    val language = LocalResources.current.language
    val began = remember(message.at, language) { DateFormat.getTimeInstance(DateFormat.MEDIUM, language).format(Date(message.at * 1000)) }
    val took = when {
        waits -> null
        message.done -> message.step?.tookMs?.let { durationText(it, japanese) }
        else -> durationText(rememberElapsed(message).toULong(), japanese)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Theme.space.x14)) {
        if (message.failed) Text(stringResource(R.string.step_failed), style = Theme.type.second, color = Theme.colors.danger)
        if (took != null) Text(took, style = Theme.type.second, color = Theme.colors.secondary)
        Text(stringResource(R.string.step_began, began), style = Theme.type.second, color = Theme.colors.tertiary)
    }
}

/** Hands [text] to another app. */
fun Context.share(text: String) =
    startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null))

private const val DETAIL_MILLIS = 2_000L

/** One text of a step under its name, with a button that copies it. */
@Composable
private fun StepText(name: String, text: String, patch: Boolean = false) {
    val context = LocalContext.current
    Column {
        Row(Modifier.height(Theme.size.heading), verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.weight(1f), style = Theme.type.label, color = Theme.colors.secondary)
            // Its tap area reaches past the text's line and edge, its icon does not.
            Box(Modifier.offset(x = Theme.space.x12).wrapContentHeight(unbounded = true)) { CopyAction(stringResource(R.string.copy_named, name)) { context.copy(name, text) } }
        }
        if (patch && isPatchLike(text)) Patch(text) else Well(text, wraps = true, style = Theme.type.terminal)
    }
}

/** Copies, and for a moment says so with a check. */
@Composable
fun CopyAction(label: String, large: Boolean = false, onCopy: () -> Unit) {
    var copied by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(copied) {
        if (copied) {
            delay(COPIED_MILLIS)
            copied = false
        }
    }
    IconAction(
        if (copied) R.drawable.ic_check else R.drawable.ic_copy,
        if (copied) stringResource(R.string.copied) else label,
        onClick = {
            onCopy()
            haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            copied = true
        },
        tint = if (large) Theme.colors.ink else Theme.colors.secondary,
        small = !large,
    )
}

private const val COPIED_MILLIS = 1_500L

fun Context.copy(label: String, text: String) =
    getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, text))

private fun isPatchLike(text: String): Boolean = text.lineSequence().any { it.startsWith("+") || it.startsWith("-") }

/** A patch as agents hand it over: its signs coloured and its lines on their grounds. */
@Composable
fun Patch(text: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    val colors = Theme.colors
    val lines = remember(text) { text.trimEnd('\n').lines() }
    SelectionContainer {
        Column(
            modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(Theme.radius.control))
                .background(colors.code)
                .padding(vertical = Theme.space.x8),
        ) {
            for (line in lines.take(maxLines)) {
                val sign = line.trimStart { it.isDigit() || it == ' ' }.firstOrNull().takeIf { !line.startsWith("+++") && !line.startsWith("---") }
                val ground = when {
                    line.startsWith("@@") -> colors.fill
                    sign == '+' -> colors.addedLine
                    sign == '-' || sign == '−' -> colors.removedLine
                    else -> Color.Transparent
                }
                Text(
                    AnnotatedString(line.ifEmpty { " " }),
                    Modifier.fillMaxWidth().background(ground).padding(horizontal = Theme.space.x12),
                    style = Theme.type.code,
                    color = if (line.startsWith("@@") || line.startsWith("+++") || line.startsWith("---")) colors.tertiary else colors.ink,
                )
            }
        }
    }
}
