package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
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
            EmptyState(stringResource(R.string.chat_empty, bot.title), Modifier.weight(1f))
        } else {
            // Laid out from the bottom, so a reply that is still being
            // written grows upwards and its last line stays in view.
            val newestFirst = messages.asReversed()
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                state = list,
                contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x12),
                reverseLayout = true,
                verticalArrangement = Arrangement.Bottom,
            ) {
                items(approvals.asReversed(), key = { "approval/${it.id}" }) { approval ->
                    ApprovalCard(hubs, machine, approval, commands, Modifier.padding(top = Theme.space.x14))
                }
                itemsIndexed(newestFirst, key = { _, message -> message.seq.toLong() }) { index, message ->
                    // The steps of one run stand together as lines of one paragraph.
                    val earlier = newestFirst.getOrNull(index + 1)
                    val joined = message.isStep && earlier?.isStep == true
                    val gap = if (joined || earlier == null) Theme.size.none else Theme.space.x14
                    Message(message, Modifier.padding(top = gap))
                }
            }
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
        )
    }
}

/** Something the bot did. A line saying that another engine answers from here on has the role, and is not one. */
private val ChatMessage.isStep: Boolean get() = role == ChatRole.ACTION && !engineChanged

@Composable
private fun Message(message: ChatMessage, modifier: Modifier = Modifier) {
    when (message.role) {
        ChatRole.USER -> Said(message.text, label = null, modifier)

        ChatRole.ROUTINE -> Said(message.text, label = stringResource(R.string.chat_from_routine), modifier)

        // Selectable: an answer is often something to copy.
        ChatRole.BOT -> SelectionContainer(modifier) { MarkdownText(message.text, Modifier.fillMaxWidth()) }

        // Written by Miniphant, not done by the bot: the conversation goes on, so it only marks the place.
        ChatRole.ACTION if message.engineChanged -> Text(
            message.text,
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
                if (message.failed) stringResource(R.string.chat_action_failed, message.text) else message.text,
                style = Theme.type.second,
                color = if (message.failed) Theme.colors.danger else Theme.colors.secondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        ChatRole.PROBLEM -> Text(
            message.text,
            modifier.fillMaxWidth(),
            style = Theme.type.body,
            color = Theme.colors.danger,
        )
    }
}

/** Something said to the bot, by the user or, with a [label], on their behalf. */
@Composable
private fun Said(text: String, label: String?, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Column(
            Modifier
                .fillMaxWidth(Theme.BUBBLE_SHARE)
                .wrapContentWidth(Alignment.End)
                .clip(RoundedCornerShape(Theme.radius.bubble))
                .background(Theme.colors.fill)
                .padding(horizontal = Theme.space.x14, vertical = Theme.space.x8),
        ) {
            if (label != null) Text(label, style = Theme.type.label, color = Theme.colors.secondary)
            Text(text, style = Theme.type.body)
        }
    }
}
