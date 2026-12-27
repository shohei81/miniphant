package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.Branch
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SentFiles
import dev.miniphant.app.SessionKey
import dev.miniphant.app.describeStatus
import dev.miniphant.app.main
import dev.miniphant.app.subagent
import dev.miniphant.app.tookMillis
import dev.miniphant.app.treeOf
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Subagent
import uniffi.mphant_ffi.SubagentStatus
import uniffi.mphant_ffi.durationText

/** How often the subagents are asked for while one is at work. */
private const val AGAIN_MILLIS = 2_000L

/** How many steps below its session's agent a subagent is still moved in. */
private const val STEPS_IN = 4

/** How many lines the list gives to what a subagent is to do. */
private const val TITLE_LINES = 2

/** The subagents of [session], and why there are none to show. */
class Subagents(val all: List<Subagent>?, val problem: String?) {
    fun find(id: String): Subagent? = all?.find { it.id == id }
}

/** The subagents of [session] as they are now, asked for while this is on screen. */
@Composable
fun rememberSubagents(hubs: HubRepository, session: SessionOf): Subagents {
    val key = session.key
    var all by remember(key) { mutableStateOf<List<Subagent>?>(null) }
    var problem by remember(key) { mutableStateOf<String?>(null) }
    val live = session.current != null && session.machine.connected
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, live, session.current?.subagents) {
        if (!live) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                try {
                    all = hubs.subagents(key)
                    problem = null
                } catch (e: HubException) {
                    problem = e.message
                }
                delay(AGAIN_MILLIS)
            } while (all.orEmpty().any { it.status == SubagentStatus.WORKING })
        }
    }
    return Subagents(all, problem)
}

/** What it is to do, else what kind of agent it is. */
@Composable
private fun Subagent.name(): String = title.ifBlank { role ?: stringResource(R.string.subagent) }

/** How it stands with a subagent. That nothing tells how it ended is not said. */
@Composable
private fun SubagentMark(status: SubagentStatus) {
    Box(Modifier.size(Theme.size.stepIcon), contentAlignment = Alignment.Center) {
        when (status) {
            SubagentStatus.WORKING -> Spinner()
            SubagentStatus.DONE -> Icon(painterResource(R.drawable.ic_check), stringResource(R.string.mark_finished), Modifier.size(Theme.size.stepIcon), tint = Theme.colors.tertiary)
            SubagentStatus.FAILED -> Icon(painterResource(R.drawable.ic_circle_x), stringResource(R.string.step_failed), Modifier.size(Theme.size.stepIcon), tint = Theme.colors.danger)
            SubagentStatus.UNKNOWN -> {}
        }
    }
}

/** The number of subagents at work, in a row or a menu. */
@Composable
fun SubagentCount(count: Int) {
    Text(count.toString(), style = Theme.type.label, color = Theme.colors.tertiary, maxLines = 1)
}

/** At the foot of a conversation: how many subagents are at work, and the way to them. */
@Composable
fun SubagentsAtWork(count: Int, onOpen: () -> Unit) {
    Row(
        Modifier
            .clickable(role = Role.Button, onClick = onOpen)
            .heightIn(min = Theme.size.iconButton),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_bot), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.secondary)
        Text(pluralStringResource(R.plurals.subagents_at_work, count, count), style = Theme.type.second, color = Theme.colors.secondary)
        Icon(painterResource(R.drawable.ic_chevron_right), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
    }
}

/** The subagents of a session: each under the one that started it, those at work first. */
@Composable
fun SubagentsScreen(hubs: HubRepository, session: SessionOf, onOpen: (String) -> Unit, onBack: () -> Unit) {
    val resources = LocalResources.current
    val subagents = rememberSubagents(hubs, session)
    val all = subagents.all
    val tree = remember(all) { treeOf(all.orEmpty()) }
    Page(top = { DetailBar(stringResource(R.string.subagents), onBack, second = session.name) }) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            val problem = if (session.machine.connected) subagents.problem else session.machine.describeStatus(resources)
            if (!session.machine.connected) Away(session.machine) else if (problem != null) Problem(problem)
            when {
                all == null -> if (problem == null) Loading(stringResource(R.string.subagents_reading))
                tree.isEmpty() -> EmptyState(stringResource(R.string.subagents_none), icon = R.drawable.ic_bot)
                else -> LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(vertical = Theme.space.x8)) {
                    items(tree, key = { it.subagent.id }) { SubagentRow(it, onOpen) }
                }
            }
        }
    }
}

@Composable
private fun SubagentRow(branch: Branch, onOpen: (String) -> Unit) {
    val one = branch.subagent
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(enabled = one.chat, role = Role.Button) { onOpen(one.id) }
            .heightIn(min = Theme.size.sessionRow)
            .padding(start = Theme.space.x16 * (1 + minOf(branch.depth, STEPS_IN)), end = Theme.space.x16, top = Theme.space.x8, bottom = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SubagentMark(one.status)
        Column(Modifier.weight(1f)) {
            Text(one.name(), style = Theme.type.body, maxLines = TITLE_LINES, overflow = TextOverflow.Ellipsis)
            val step = one.step?.let { listOfNotNull(it.title, it.target?.lineSequence()?.firstOrNull()).joinToString(" ") }
            val second = listOfNotNull(one.role.takeIf { one.title.isNotBlank() }, step).joinToString(" · ")
            if (second.isNotEmpty()) Text(second, style = Theme.type.second, color = Theme.colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        rememberTook(one)?.let { Text(durationText(it, isJapanese()), style = Theme.type.label, color = Theme.colors.tertiary, maxLines = 1) }
        if (one.chat) Icon(painterResource(R.drawable.ic_chevron_right), null, Modifier.size(Theme.size.stepIcon), tint = Theme.colors.tertiary)
    }
}

/** How long it took, second by second while it works. */
@Composable
private fun rememberTook(subagent: Subagent): ULong? {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(subagent.status) {
        if (subagent.status != SubagentStatus.WORKING) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                now = System.currentTimeMillis()
                delay(1000)
            }
        }
    }
    return subagent.tookMillis(now)
}

/** The subagents a step started ([ids]), each with the way to its conversation. */
@Composable
fun StartedSubagents(subagents: Subagents, ids: List<String>, onOpen: (String) -> Unit) {
    SettingsGroup(label = null) {
        for (id in ids) {
            val one = subagents.find(id)
            row {
                SettingsRow(
                    one?.name() ?: stringResource(R.string.subagent),
                    second = one?.role?.takeIf { one.title.isNotBlank() },
                    onClick = { onOpen(id) }.takeIf { one == null || one.chat },
                    leading = { SubagentMark(one?.status ?: SubagentStatus.UNKNOWN) },
                )
            }
        }
    }
}

/** The conversation of the subagent [key], to read. */
@Composable
fun SubagentScreen(
    hubs: HubRepository,
    habits: Habits,
    sent: SentFiles,
    machine: MachineState?,
    key: SessionKey,
    onSubagent: (String) -> Unit,
    onBack: () -> Unit,
) {
    val session = rememberSession(hubs, machine, key.main, onBack) ?: return
    val subagents = rememberSubagents(hubs, session)
    val one = subagents.find(key.subagent)
    val (messages, failed) = rememberChat(hubs, key, session.current != null && session.machine.connected, atRest = one != null && one.status != SubagentStatus.WORKING)
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)
    val stepsOpen by habits.stepsOpen.flow.collectAsStateWithLifecycle()
    var step by remember { mutableStateOf<ChatMessage?>(null) }
    val working = one?.status == SubagentStatus.WORKING
    // A step that runs says it by itself.
    val says = working && messages?.lastOrNull()?.let { it.step != null && !it.done } != true
    val files = remember(key) { SessionFiles(hubs, key.main) }
    val sentFiles = remember(key) { FilesOf(sent, key.main) }
    CompositionLocalProvider(LocalFiles provides files, LocalFilesOf provides sentFiles) {
        Page(
            top = {
                if (search.open) {
                    val loaded = messages.orEmpty().size
                    SearchBar(search, if (loaded == 0) stringResource(R.string.search_conversation) else pluralStringResource(R.plurals.search_messages, loaded, loaded))
                } else {
                    DetailBar(
                        one?.name() ?: stringResource(R.string.subagent),
                        onBack,
                        second = listOfNotNull(one?.role?.takeIf { one.title.isNotBlank() }, session.name).joinToString(" · "),
                    ) { IconAction(R.drawable.ic_search, stringResource(R.string.search), search::show) }
                }
            },
            keyboard = true,
        ) { padding ->
            Column(Modifier.fillMaxSize().padding(padding)) {
                val problem = if (session.machine.connected) failed else session.machine.describeStatus(LocalResources.current)
                if (messages == null && problem == null) {
                    Box(Modifier.weight(1f)) { Loading(stringResource(R.string.session_chat_loading)) }
                } else {
                    Conversation(
                        messages.orEmpty(),
                        search,
                        rememberLazyListState(),
                        empty = stringResource(R.string.session_chat_none),
                        Modifier.weight(1f),
                        below = if (says) 1 else 0,
                        running = working,
                        stepsOpen = stepsOpen,
                        onStep = { step = it },
                        newest = {
                            if (!says) return@Conversation
                            item(key = "working") {
                                Loading(stringResource(R.string.mark_working), Modifier.padding(top = Theme.space.x14), rail = Theme.size.none, tight = true)
                            }
                        },
                    )
                }
                if (!session.machine.connected) Away(session.machine) else if (problem != null) Problem(problem)
            }
        }
    }
    step?.let { shown ->
        StepSheet(
            hubs,
            key,
            messages?.find { it.seq == shown.seq } ?: shown,
            waits = false,
            session = session,
            onSubagent = onSubagent,
            onDismiss = { step = null },
        )
    }
}
