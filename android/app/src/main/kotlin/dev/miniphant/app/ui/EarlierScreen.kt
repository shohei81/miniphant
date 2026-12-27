package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.Earlier
import dev.miniphant.app.EarlierFound
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.around
import dev.miniphant.app.besides
import dev.miniphant.app.folderName
import dev.miniphant.app.listsEarlier
import dev.miniphant.app.matches
import dev.miniphant.app.searchesEarlier
import dev.miniphant.app.soughtInside
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.NewSession

/** How long after the last key the conversations are looked into. */
private const val TYPED_MILLIS = 300L

/** How many lines of what was said a hit shows. */
private const val HIT_LINES = 2

/** What a machine answered: its conversations, or why there are none. */
private class Kept(val conversations: List<Earlier>, val problem: String? = null)

/** What was found in what was said; [more] when somebody did not get through all of it. */
private class Inside(val query: String, val found: List<EarlierFound>, val more: Boolean)

/** The conversations the agents of all machines kept, to go on with one: by what they are called, and by what was said in them. */
@Composable
fun EarlierScreen(
    hubs: HubRepository,
    habits: Habits,
    machines: List<MachineState>,
    /** What was looked for where the user came from. */
    before: String,
    onOpened: (SessionKey) -> Unit,
    onBack: () -> Unit,
) {
    val commands = rememberCommands()
    val viewport = rememberViewport()
    var query by rememberSaveable { mutableStateOf(before) }

    val listing = machines.filter { it.listsEarlier }.map { it.id }
    val kept = remember { mutableStateMapOf<String, Kept>() }
    LaunchedEffect(listing) {
        for (id in listing) {
            launch {
                kept[id] = try {
                    Kept(hubs.conversations(id).map { Earlier(id, it) })
                } catch (e: HubException) {
                    Kept(kept[id]?.conversations.orEmpty(), e.message)
                }
            }
        }
    }
    val all = remember(kept.toMap()) { kept.values.flatMap { it.conversations }.sortedByDescending { it.conversation.usedAt } }
    val named = remember(all, query) { all.filter { it.conversation.matches(query) } }

    val sought = soughtInside(query)
    val searching = machines.filter { it.searchesEarlier }.map { it.id }
    var inside by remember { mutableStateOf<Inside?>(null) }
    LaunchedEffect(sought, searching) {
        if (sought == null || searching.isEmpty()) return@LaunchedEffect
        delay(TYPED_MILLIS)
        inside = coroutineScope {
            val answers = searching.map { id ->
                async {
                    try {
                        val answer = hubs.findConversations(id, sought)
                        Inside(sought, answer.found.map { EarlierFound(Earlier(id, it.conversation), it) }, answer.truncated)
                    } catch (_: HubException) {
                        Inside(sought, emptyList(), more = true)
                    }
                }
            }.awaitAll()
            Inside(sought, answers.flatMap { it.found }, answers.any { it.more })
        }
    }
    val looks = sought != null && searching.isNotEmpty()
    val now = inside?.takeIf { looks && it.query == sought }
    val found = remember(now, named) { now?.let { besides(named, it.found) }.orEmpty() }

    /** Where it is, on which machine if there are several. */
    fun place(one: Earlier): List<String> =
        listOfNotNull(folderName(one.conversation.cwd), machines.find { it.id == one.machineId }?.name.takeIf { machines.size > 1 })

    fun open(one: Earlier) {
        if (commands.busy) return
        val conversation = one.conversation
        conversation.session?.let { return onOpened(SessionKey(one.machineId, it)) }
        commands.send {
            val opened = hubs.newSession(
                one.machineId,
                NewSession(conversation.cwd, conversation.agent, viewport = viewport(conversation.agent), vim = habits.vim.value, resume = conversation.id),
            )
            onOpened(SessionKey(one.machineId, opened))
        }
    }

    val open = stringResource(R.string.earlier_open)
    Page(top = { DetailBar(stringResource(R.string.earlier), onBack) }, commands = commands, keyboard = true) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            SearchField(query, { query = it }, stringResource(R.string.search), Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8))
            if (commands.busy) Loading(stringResource(R.string.new_session_opening))
            LazyColumn(Modifier.weight(1f)) {
                for ((id, machine) in kept) {
                    val name = machines.find { it.id == id }?.name
                    if (machine.problem != null && name != null) {
                        item(key = "problem/$id") { Problem(stringResource(R.string.earlier_failed, name, machine.problem)) }
                    }
                }
                items(named, key = { it.key }) { one ->
                    ListRow(
                        title = one.conversation.title,
                        second = place(one).joinToString(" · "),
                        onClick = { open(one) },
                        activeAt = one.conversation.usedAt,
                        note = open.takeIf { one.conversation.session != null },
                    ) { AgentTile(one.conversation.agent) }
                }
                if (listing.any { it !in kept }) {
                    item(key = "reading") { Loading(stringResource(R.string.earlier_reading)) }
                } else if (named.isEmpty() && !looks) {
                    item(key = "none") { Note(stringResource(if (query.isBlank()) R.string.earlier_none else R.string.search_none)) }
                }
                if (looks) {
                    item(key = "said") { SectionHeader(stringResource(R.string.earlier_said), Modifier.padding(top = Theme.space.x20)) }
                    items(found, key = { "said/${it.earlier.key}" }) { (one, hit) ->
                        ListRow(
                            title = around(hit.text, sought.orEmpty()),
                            second = (listOf(one.conversation.title) + place(one)).joinToString(" · "),
                            onClick = { open(one) },
                            activeAt = one.conversation.usedAt,
                            note = open.takeIf { one.conversation.session != null },
                            titleLines = HIT_LINES,
                            highlight = Highlight(sought.orEmpty()),
                        ) { AgentTile(one.conversation.agent) }
                    }
                    when {
                        now == null -> item(key = "looking") { Loading(stringResource(R.string.earlier_reading)) }
                        now.more -> item(key = "more") { Note(stringResource(R.string.earlier_more)) }
                        found.isEmpty() -> item(key = "nothing") { Note(stringResource(R.string.search_none)) }
                    }
                }
            }
        }
    }
}
