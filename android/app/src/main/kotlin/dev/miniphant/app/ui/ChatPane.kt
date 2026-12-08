package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.Status

/**
 * The conversation with a bot: what was said, what the bot did, what it may
 * only do once allowed, and a field to say more.
 */
@Composable
fun ChatPane(
    hubs: HubRepository,
    machine: MachineState,
    bot: Bot,
    commands: Commands,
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
    LaunchedEffect(messages.lastOrNull(), approvals.size, bot.busy) {
        if (following) list.scrollToItem(0)
    }
    var draft by rememberSaveable(key) { mutableStateOf("") }

    Column(modifier) {
        if (messages.isEmpty() && approvals.isEmpty()) {
            Box(Modifier.weight(1f).fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    stringResource(R.string.chat_empty, bot.title),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        } else {
            // Laid out from the bottom, so a reply that is still being
            // written grows upwards and its last line stays in view.
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                state = list,
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                reverseLayout = true,
                verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.Top),
            ) {
                items(approvals.asReversed(), key = { "approval/${it.id}" }) { approval ->
                    ApprovalCard(hubs, machine, approval, commands)
                }
                items(messages.asReversed(), key = { it.seq.toLong() }) { message -> Message(message) }
            }
        }

        if (!connected) {
            Text(
                machine.describeStatus(LocalResources.current),
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        } else if (machine.readOnly) {
            ReadOnlyLine()
        }
        if (bot.busy) {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Text(
                    stringResource(R.string.chat_working, bot.title),
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                TextButton(onClick = { commands.send { hubs.stop(key) } }, enabled = machine.controllable) {
                    Icon(painterResource(R.drawable.ic_stop), contentDescription = null, Modifier.size(18.dp))
                    Text(stringResource(R.string.stop), Modifier.padding(start = 4.dp))
                }
            }
        }
        OutlinedTextField(
            value = draft,
            onValueChange = { draft = it },
            modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
            enabled = machine.controllable,
            placeholder = { Text(stringResource(R.string.chat_hint, bot.title)) },
            trailingIcon = {
                IconButton(
                    onClick = {
                        val text = draft.trim()
                        commands.send {
                            hubs.say(key, text)
                            // Only a message the hub took leaves the field. A busy bot answers it afterwards.
                            if (draft.trim() == text) draft = ""
                            scope.launch { list.scrollToItem(0) }
                        }
                    },
                    enabled = machine.controllable && draft.isNotBlank(),
                ) {
                    Icon(painterResource(R.drawable.ic_send), stringResource(R.string.send))
                }
            },
            maxLines = 5,
        )
    }
}

@Composable
private fun Message(message: ChatMessage) {
    when (message.role) {
        ChatRole.USER -> Said(message.text, label = null, MaterialTheme.colorScheme.primaryContainer)

        ChatRole.ROUTINE -> Said(
            message.text,
            label = stringResource(R.string.chat_from_routine),
            MaterialTheme.colorScheme.secondaryContainer,
        )

        // Selectable: an answer is often something to copy.
        ChatRole.BOT -> SelectionContainer { MarkdownText(message.text, Modifier.fillMaxWidth()) }

        ChatRole.ACTION -> Row(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // The width is kept when the action is over, so the lines of a run stay aligned.
            Box(Modifier.size(12.dp)) {
                if (!message.done) CircularProgressIndicator(strokeWidth = 2.dp)
            }
            Text(
                if (message.failed) stringResource(R.string.chat_action_failed, message.text) else message.text,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
                color = if (message.failed) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        ChatRole.PROBLEM -> Surface(
            Modifier.fillMaxWidth(),
            shape = MaterialTheme.shapes.medium,
            color = MaterialTheme.colorScheme.errorContainer,
        ) {
            Text(message.text, Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium)
        }
    }
}

/** Something said to the bot, by the user or, with a [label], on their behalf. */
@Composable
private fun Said(text: String, label: String?, color: Color) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        Surface(Modifier.widthIn(max = 320.dp), shape = MaterialTheme.shapes.large, color = color) {
            Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp)) {
                if (label != null) Text(label, style = MaterialTheme.typography.labelSmall)
                Text(text, style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}
