package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Question

/** How often a waiting session's card reads what it asks. */
private const val QUESTION_POLL_MILLIS = 2_000L

/**
 * A coding agent's question, drawn as a terminal prompt: its text, one
 * tappable row per choice with a `❯` cursor, and a field to type a reply.
 * The question is read from the hub again before anything is pressed; [note]
 * says when the question changed or went away under the user.
 */
@Composable
fun InteractiveQuestionCard(
    hubs: HubRepository,
    key: SessionKey,
    commands: Commands,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    fallback: String? = null,
    header: (@Composable () -> Unit)? = null,
    footer: (@Composable () -> Unit)? = null,
) {
    var question by remember(key) { mutableStateOf<Question?>(null) }
    var note by remember(key) { mutableStateOf<Int?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    val now = hubs.question(key)
                    if (now != question) {
                        question = now
                        note = null
                    }
                } catch (_: HubException) {
                    // Read again shortly; an answer is checked on the hub anyway.
                }
                delay(QUESTION_POLL_MILLIS)
            }
        }
    }

    val asked = question
    val canAnswer = enabled && !commands.busy
    val state = remember(key) { TextFieldState() }
    val typed = state.text.toString()

    fun record(answer: Answered) {
        when (answer) {
            is Answered.Pressed -> {
                note = null
                state.setTextAndPlaceCursorAtEnd("")
            }
            is Answered.Changed -> {
                question = answer.question
                note = if (answer.question == null) R.string.question_gone else R.string.question_changed
            }
        }
    }

    fun press(keys: List<String>) {
        val current = asked
        commands.send {
            if (current == null) {
                hubs.keys(key, keys)
            } else {
                record(hubs.answer(key, current.seen, keys))
            }
        }
    }

    fun sendText() {
        val text = typed.trim()
        if (text.isEmpty()) return
        val current = asked
        commands.send {
            // A reply to a free-form question goes to the agent; while the
            // agent is blocked the hub refuses a prompt, so fall back to keys.
            var delivered = false
            if (text.length > 1) {
                try {
                    hubs.prompt(key, text)
                    delivered = true
                } catch (_: HubException) {
                    // Take the terminal's keys path below.
                }
            }
            if (!delivered && current != null && text.length == 1) {
                record(hubs.answer(key, current.seen, listOf(text, "enter")))
            } else {
                if (!delivered) hubs.keys(key, listOf(text, "enter"))
                state.setTextAndPlaceCursorAtEnd("")
            }
        }
    }

    Card(modifier) {
        header?.invoke()
        if (asked != null) {
            Text(
                asked.text.trim(),
                style = Theme.type.body,
                color = Theme.colors.ink,
            )
        }
        if (!fallback.isNullOrEmpty() && fallback.trim() != asked?.text?.trim()) {
            Well(fallback, maxHeight = Theme.size.wellMax, wraps = true)
        }
        for ((index, choice) in asked?.choices.orEmpty().withIndex()) {
            val shape = RoundedCornerShape(Theme.radius.control)
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(shape)
                    .clickable(
                        enabled = canAnswer,
                        role = Role.Button,
                        onClick = { press(listOf(choice.key)) },
                    )
                    .background(if (index == 0) Theme.colors.accentSoft else Theme.colors.background)
                    .padding(horizontal = Theme.space.x8, vertical = Theme.space.x8),
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    if (index == 0) "❯" else " ",
                    style = Theme.type.code,
                    color = if (index == 0) Theme.colors.accent else Theme.colors.tertiary,
                )
                val prefix = "${choice.key}."
                if (!choice.label.startsWith(prefix) && !choice.label.startsWith("${choice.key})")) {
                    Text(
                        prefix,
                        style = Theme.type.code,
                        color = Theme.colors.secondary,
                    )
                }
                Text(
                    choice.label,
                    style = Theme.type.body,
                    color = Theme.colors.ink,
                )
            }
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("❯", style = Theme.type.code, color = Theme.colors.accent)
            val shape = RoundedCornerShape(Theme.radius.control)
            BasicTextField(
                state = state,
                modifier = Modifier.weight(1f).heightIn(min = Theme.size.field),
                enabled = canAnswer,
                textStyle = Theme.type.body.copy(color = Theme.colors.ink),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send, autoCorrectEnabled = false),
                onKeyboardAction = { sendText() },
                lineLimits = TextFieldLineLimits.SingleLine,
                cursorBrush = SolidColor(Theme.colors.ink),
                decorator = TextFieldDecorator { inner ->
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .border(Theme.size.line, Theme.colors.line, shape)
                            .padding(horizontal = Theme.space.x12, vertical = Theme.space.x10),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        if (typed.isEmpty()) {
                            Text(
                                stringResource(R.string.question_response_hint),
                                style = Theme.type.body,
                                color = Theme.colors.tertiary,
                                maxLines = 1,
                            )
                        }
                        inner()
                    }
                },
            )
            IconAction(
                R.drawable.ic_up,
                stringResource(R.string.send),
                onClick = { sendText() },
                enabled = canAnswer && typed.isNotBlank(),
            )
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        ) {
            PillButton(
                "Esc",
                onClick = { press(listOf("esc")) },
                Modifier.weight(1f),
                enabled = canAnswer,
                small = true,
            )
            if (asked?.choices.isNullOrEmpty()) {
                PillButton(
                    "Enter",
                    onClick = { press(listOf("enter")) },
                    Modifier.weight(1f),
                    enabled = canAnswer,
                    small = true,
                )
            }
        }
        note?.let { Text(stringResource(it), style = Theme.type.label, color = Theme.colors.secondary) }
        footer?.invoke()
    }
}
