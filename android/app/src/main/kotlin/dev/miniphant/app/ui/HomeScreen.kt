package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.Answer
import dev.miniphant.app.Asked
import dev.miniphant.app.Drafts
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.NewVersions
import dev.miniphant.app.Notifier
import dev.miniphant.app.Questions
import dev.miniphant.app.R
import dev.miniphant.app.Seen
import dev.miniphant.app.SessionFilter
import dev.miniphant.app.SessionKey
import dev.miniphant.app.age
import dev.miniphant.app.heading
import dev.miniphant.app.listsEarlier
import dev.miniphant.app.matches
import dev.miniphant.app.place
import dev.miniphant.app.runs
import dev.miniphant.app.spoken
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Status

/** The two pages of Home. */
enum class HomePage(@param:DrawableRes val icon: Int, @param:StringRes val label: Int) {
    Sessions(R.drawable.ic_message_square, R.string.sessions),
    Machines(R.drawable.ic_server, R.string.machines),
}

private val SessionFilter.label: Int
    @StringRes get() = when (this) {
        SessionFilter.All -> R.string.filter_all
        SessionFilter.Waiting -> R.string.filter_waiting
        SessionFilter.Working -> R.string.filter_working
        SessionFilter.Finished -> R.string.filter_finished
    }

/** Where the rows and cards of Home lead. */
class HomeWays(
    val session: (SessionKey) -> Unit,
    /** The shell beside an agent. */
    val terminal: suspend (SessionKey) -> Unit,
    /** What the agent itself shows in its terminal. */
    val agentScreen: (SessionKey) -> Unit,
    val changes: (SessionKey) -> Unit,
    val machine: (String) -> Unit,
    /** How to reach that machine away from home. */
    val anywhere: (String) -> Unit,
    /** On this machine at first, if one is given. */
    val newSession: (machine: String?) -> Unit,
    /** The same, for what was written to a session that has ended. */
    val newSessionFor: (SessionKey) -> Unit,
    val addMachine: () -> Unit,
    /** Adds the machine that lives in the app, and shows its sessions. */
    val demo: () -> Unit,
    val settings: () -> Unit,
    /** The conversations the agents kept, those with these words first. */
    val earlier: (query: String) -> Unit,
)

/** Every session on the machines the user leaves in, or the machines; the switch at the top left tells which. */
@Composable
fun HomeScreen(
    hubs: HubRepository,
    notifier: Notifier,
    habits: Habits,
    questions: Questions,
    drafts: Drafts,
    newVersions: NewVersions,
    machines: List<MachineState>,
    page: HomePage,
    onPage: (HomePage) -> Unit,
    ways: HomeWays,
) {
    val commands = rememberCommands()
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    Page(
        top = {
            Header(
                pane = stringResource(page.label),
                leading = {
                    IconSwitch(HomePage.entries, page, onPage, icon = { it.icon }) { stringResource(it.label) }
                },
                trailing = {
                    Capsule {
                        if (page == HomePage.Machines) {
                            IconAction(R.drawable.ic_plus, stringResource(R.string.add_machine), ways.addMachine)
                        } else {
                            IconAction(
                                R.drawable.ic_plus,
                                stringResource(R.string.new_session),
                                { ways.newSession(null) },
                                enabled = machines.any { it.active && !it.readOnly },
                            )
                        }
                        IconAction(R.drawable.ic_settings, stringResource(R.string.settings), ways.settings)
                    }
                },
            )
        },
        commands = commands,
    ) { padding ->
        when {
            machines.isEmpty() -> Column(Modifier.fillMaxSize().padding(padding)) {
                NewsCards(hubs, yours.untold, Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8))
                EmptyState(
                    stringResource(R.string.no_machines_title),
                    Modifier.weight(1f),
                    hint = stringResource(R.string.no_machines_hint),
                    icon = R.drawable.ic_server,
                ) {
                    PillButton(stringResource(R.string.add_machine), ways.addMachine, kind = ButtonKind.Primary, icon = R.drawable.ic_plus)
                    PillButton(stringResource(R.string.demo_try), ways.demo)
                }
            }
            page == HomePage.Machines -> MachineCards(hubs, newVersions, machines, ways, padding)
            else -> Sessions(hubs, notifier, habits, questions, drafts, newVersions, machines.filter { it.on }, commands, ways, onMachines = { onPage(HomePage.Machines) }, padding)
        }
    }
}

/** Says that nothing here is real, and leads to the user's own computer. */
@Composable
fun DemoCard(onAddMachine: () -> Unit, modifier: Modifier = Modifier) {
    CardOf(modifier.fillMaxWidth()) {
        Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            Text(stringResource(R.string.demo_title), Modifier.semantics { heading() }, style = Theme.type.strong)
            Text(stringResource(R.string.demo_body), style = Theme.type.label, color = Theme.colors.secondary)
            PillButton(stringResource(R.string.add_machine), onAddMachine, kind = ButtonKind.Primary, small = true, icon = R.drawable.ic_plus)
        }
    }
}

/** How long the line that says what was answered stands in the card's place. */
private const val ANSWERED_MILLIS = 4_000L

/** A session with the machine it is on. */
private class Placed(val machine: MachineState, val session: Session) {
    val key = SessionKey(machine.id, session.id)

    /** Its place among the cards. */
    val card = "card/${machine.id}/${session.id}"
}

@Composable
private fun Sessions(
    hubs: HubRepository,
    notifier: Notifier,
    habits: Habits,
    questions: Questions,
    drafts: Drafts,
    newVersions: NewVersions,
    machines: List<MachineState>,
    commands: Commands,
    ways: HomeWays,
    onMachines: () -> Unit,
    padding: PaddingValues,
) {
    var query by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(SessionFilter.All) }
    var only by rememberSaveable { mutableStateOf<String?>(null) }
    val asked by questions.asked.collectAsStateWithLifecycle()
    val answered by questions.answered.collectAsStateWithLifecycle()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { questions.look { awaitCancellation() } } }

    // A card stays a moment after its answer, to say what it was.
    val fresh = remember { mutableStateMapOf<SessionKey, Answer>() }
    val opened = remember { System.currentTimeMillis() / 1000 }
    for ((key, answers) in answered) {
        val answer = answers.last()
        LaunchedEffect(key, answer) {
            if (answer.at < opened) return@LaunchedEffect
            fresh[key] = answer
            delay(ANSWERED_MILLIS)
            fresh -= key
        }
    }

    val chosen = machines.filter { machine -> machine.id == only || machines.none { it.id == only } }
    val all = chosen.flatMap { machine -> machine.sessions.sortedByDescending { it.pinned }.map { Placed(machine, it) } }
    val shown = all.filter { filter.takes(it.session) && it.session.matches(query) }
    val waiting = if (filter == SessionFilter.All || filter == SessionFilter.Waiting) {
        // Who waits longest comes first.
        shown.filter { it.session.status == SessionStatus.BLOCKED || it.key in fresh }.sortedBy { it.session.activeAt ?: ULong.MAX_VALUE }
    } else {
        emptyList()
    }
    // One card is open at a time: the first, or the one that was tapped.
    var unfolded by rememberSaveable { mutableStateOf<String?>(null) }
    val open = waiting.find { it.card == unfolded } ?: waiting.firstOrNull()
    val stood = remember(open?.card) { Seen() }
    val list = rememberLazyListState()
    // With another machine there, the line over its sessions is enough.
    val away = machines.firstOrNull { it.silence != null }.takeIf { machines.none { it.connected } }?.takeIf { rememberSilent(it) }
    val narrowed = query.isNotBlank() || filter != SessionFilter.All
    Told(all, asked)
    val arrived = rememberArrived(hubs)
    val update = newVersions.card()
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    val hiding = rememberHidingOffer(notifier, habits)
    // The list keeps what was at its top there, and would leave it above the screen.
    LaunchedEffect(hiding != null) { if (hiding != null) list.scrollToItem(0) }
    LazyColumn(Modifier.fillMaxSize(), list, contentPadding = padding) {
        hiding?.let {
            item(key = "hiding") { it(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12)) }
        }
        update?.let {
            item(key = "update") {
                it(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12))
            }
        }
        if (yours.untold.isNotEmpty()) {
            item(key = "news") {
                NewsCards(hubs, yours.untold, Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12))
            }
        }
        away?.let { machine ->
            item(key = "away") {
                AwayCard(machine, { ways.anywhere(machine.id) }, Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12))
            }
        }
        if (machines.isNotEmpty() && machines.all { it.demo }) {
            item(key = "demo") {
                DemoCard(ways.addMachine, Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12))
            }
        }
        items(arrived.entries.toList(), key = { "arrived/${it.key}" }) { (from, came) ->
            ArrivedCard(hubs, from, came, Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12))
        }
        items(drafts.stranded.entries.toList(), key = { "stranded/${it.key}" }) { (session, draft) ->
            StrandedCard(
                draft.text,
                machines,
                onSession = {
                    drafts.move(session, it)
                    ways.session(it)
                },
                onNew = { ways.newSessionFor(session) },
                onDiscard = { drafts.discard(session) },
                Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12),
            )
        }
        item(key = "search") {
            SearchField(query, { query = it }, stringResource(R.string.search), Modifier.padding(horizontal = Theme.space.x16))
        }
        item(key = "chips") {
            Row(Modifier.padding(top = Theme.space.x12, bottom = Theme.space.x4), verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier
                        .weight(1f)
                        .horizontalScroll(rememberScrollState())
                        .padding(start = Theme.space.x16, end = Theme.space.x6)
                        .selectableGroup(),
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
                ) {
                    for (entry in SessionFilter.entries) {
                        Chip(stringResource(entry.label), selected = entry == filter, onClick = { filter = entry })
                    }
                }
                if (machines.size > 1) {
                    MachineFilter(machines, only, { only = it }, Modifier.padding(end = Theme.space.x16))
                }
            }
        }
        if (waiting.isNotEmpty()) {
            item(key = "needs") {
                Row(
                    Modifier
                        .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x14, bottom = Theme.space.x8)
                        .semantics(mergeDescendants = true) { heading() },
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
                ) {
                    Text(
                        stringResource(R.string.needs_you),
                        style = Theme.type.label.copy(fontWeight = FontWeight.SemiBold),
                    )
                    Text(waiting.size.toString(), style = Theme.type.label, color = Theme.colors.secondary)
                }
            }
            items(waiting, key = { it.card }) { placed ->
                val now = asked[placed.key]
                val answer = fresh[placed.key]
                NeedsYou(
                    placed,
                    folded = placed !== open,
                    line = now?.question?.heading(LocalResources.current),
                    onUnfold = { unfolded = placed.card },
                    onOpen = { ways.session(placed.key) },
                ) {
                    when {
                        now != null -> Ask(
                            questions,
                            placed.key,
                            now,
                            commands,
                            onScreen = { ways.agentScreen(placed.key) },
                            enabled = placed.machine.controllable,
                            compact = true,
                            stood = stood,
                            list = list,
                        )
                        answer != null -> AnsweredLine(answer)
                        else -> Loading(stringResource(R.string.reading_question), rail = Theme.size.none)
                    }
                }
            }
        }
        if (machines.isEmpty()) {
            item(key = "off") {
                PillButton(stringResource(R.string.machines_off), onMachines, Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x12), small = true, icon = R.drawable.ic_server)
            }
        }
        for (machine in chosen) {
            val rows = shown.filter { it.machine.id == machine.id && it !in waiting }
            if (narrowed && rows.isEmpty()) continue
            item(key = machine.id) { MachineHeader(machine) { ways.machine(machine.id) } }
            // While the machine cannot be asked the rows show what was last known.
            val stale = !machine.connected
            items(rows, key = { "${machine.id}/${it.session.id}" }) { placed ->
                SessionRow(hubs, placed, commands, ways, Modifier.alpha(if (stale) Theme.DIMMED else 1f))
            }
            if (!stale && !narrowed && machine.sessions.isEmpty()) {
                item(key = "${machine.id}/empty") {
                    if (machine.controllable) {
                        SettingsRow(stringResource(R.string.no_sessions_hint), icon = R.drawable.ic_plus, onClick = { ways.newSession(machine.id) }) {}
                    } else {
                        Note(stringResource(R.string.no_sessions))
                    }
                }
            }
        }
        if (narrowed && shown.isEmpty()) {
            item(key = "none") {
                Column(Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x12), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                    Note(stringResource(R.string.search_none), rail = Theme.size.none)
                    PillButton(
                        stringResource(R.string.no_sessions_found),
                        onClick = {
                            query = ""
                            filter = SessionFilter.All
                        },
                        small = true,
                    )
                }
            }
        }
        if (chosen.any { it.listsEarlier }) {
            item(key = "earlier") {
                SettingsRow(
                    stringResource(R.string.earlier),
                    Modifier.padding(top = Theme.space.x12),
                    icon = R.drawable.ic_history,
                    onClick = { ways.earlier(query.trim()) },
                )
            }
        }
    }
}

/** Has a screen reader say which of the sessions on show wait or have finished from now on: they only move in the list. */
@Composable
private fun Told(all: List<Placed>, asked: Map<SessionKey, Asked>) {
    val view = LocalView.current
    val resources = LocalResources.current
    val now = all.associate { placed ->
        val name = placed.session.name
        placed.key to when (placed.session.status) {
            SessionStatus.BLOCKED -> asked[placed.key]?.let { "$name: ${it.question?.spoken(resources) ?: resources.getString(R.string.waiting_for_answer)}" }
            SessionStatus.DONE -> resources.getString(R.string.notification_finished_title, name)
            else -> null
        }
    }
    val before = remember { Ref<Map<SessionKey, String?>>() }
    LaunchedEffect(now) {
        val known = before.value.orEmpty()
        for ((key, words) in now) if (words != null && key in known && words != known[key]) view.say(words)
        before.value = now
    }
}

/** The [text] of what came back from a session that has ended, and the ways to send it all the same: to one of the others, or to a new one. */
@Composable
private fun StrandedCard(
    text: String,
    machines: List<MachineState>,
    onSession: (SessionKey) -> Unit,
    onNew: () -> Unit,
    onDiscard: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    CardOf(modifier) {
        Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            Text(stringResource(R.string.stranded_title), Modifier.semantics { heading() }, style = Theme.type.strong)
            Text(text, style = Theme.type.step, maxLines = STRANDED_LINES, overflow = TextOverflow.Ellipsis)
            Text(stringResource(R.string.stranded_why), style = Theme.type.label, color = Theme.colors.secondary)
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                PillButton(stringResource(R.string.stranded_choose), { choosing = true }, kind = ButtonKind.Primary, small = true)
                PillButton(stringResource(R.string.discard), onDiscard, kind = ButtonKind.Danger, small = true)
            }
        }
    }
    if (!choosing) return
    LowerSheet(onDismiss = { choosing = false }) {
        SheetTitle(stringResource(R.string.stranded_choose)) {
            IconAction(R.drawable.ic_x, stringResource(R.string.close), { choosing = false }, tint = Theme.colors.secondary)
        }
        LazyColumn(Modifier.weight(1f, fill = false).navigationBarsPadding()) {
            item {
                SettingsRow(
                    stringResource(R.string.new_session),
                    icon = R.drawable.ic_plus,
                    onClick = {
                        choosing = false
                        onNew()
                    },
                ) {}
            }
            for (machine in machines.filter { it.controllable }) {
                items(machine.sessions.filter { it.agent != null }, key = { "${machine.id}/${it.id}" }) { session ->
                    ListRow(
                        session.name,
                        listOf(session.runs(LocalResources.current), machine.name).joinToString(" · "),
                        onClick = {
                            choosing = false
                            onSession(SessionKey(machine.id, session.id))
                        },
                        mark = session.mark,
                        activeAt = session.activeAt,
                    ) { AgentTile(session.agent) }
                }
            }
        }
    }
}

/** How much of what came back its card shows. */
private const val STRANDED_LINES = 3

/** Narrows the list down to one machine. */
@Composable
private fun MachineFilter(machines: List<MachineState>, only: String?, onOnly: (String?) -> Unit, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    val chosen = machines.find { it.id == only }
    Box(modifier) {
        Chip(
            chosen?.name,
            selected = chosen != null,
            onClick = { open = true },
            icon = chosen?.icon ?: R.drawable.ic_server,
            trailing = R.drawable.ic_chevron_down,
            spoken = chosen?.name ?: stringResource(R.string.all_machines),
        )
        Menu(open, onDismiss = { open = false }) {
            MenuItem(
                stringResource(R.string.all_machines),
                onClick = {
                    open = false
                    onOnly(null)
                },
                icon = R.drawable.ic_server,
                chosen = chosen == null,
            )
            for (machine in machines) {
                MenuItem(
                    machine.name,
                    onClick = {
                        open = false
                        onOnly(machine.id)
                    },
                    icon = machine.icon,
                    chosen = machine.id == only,
                )
            }
        }
    }
}

/** A waiting session as a card with [ask], its question and answers; [folded] it is one row with the question's [line]. The head leads to the session. */
@Composable
private fun NeedsYou(
    placed: Placed,
    folded: Boolean,
    line: String?,
    onUnfold: () -> Unit,
    onOpen: () -> Unit,
    ask: @Composable () -> Unit,
) {
    val session = placed.session
    Panel(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8)) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(
                    role = Role.Button,
                    onClickLabel = stringResource(if (folded) R.string.show_question else R.string.open_named, session.name),
                    onClick = if (folded) onUnfold else onOpen,
                )
                .heightIn(min = if (folded) Theme.size.row else Theme.size.none)
                .padding(start = Theme.space.x16, end = Theme.space.x16, top = if (folded) Theme.size.none else Theme.space.x14, bottom = if (folded) Theme.size.none else Theme.space.x10),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AgentMark(session.agent, tint = Theme.colors.ink)
            Text(
                session.name,
                if (folded) Modifier.widthIn(max = Theme.size.value) else Modifier.weight(1f),
                style = (if (folded) Theme.type.strong else Theme.type.second.copy(fontWeight = FontWeight.SemiBold)),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (folded) {
                Text(
                    line ?: stringResource(R.string.mark_waiting),
                    Modifier.weight(1f),
                    style = Theme.type.second,
                    color = Theme.colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Icon(painterResource(R.drawable.ic_chevron_down), null, Modifier.size(Theme.size.stepIcon), tint = Theme.colors.tertiary)
            } else {
                val age = session.activeAt?.let { LocalResources.current.age(System.currentTimeMillis() / 1000 - it.toLong()) }
                Text(
                    listOfNotNull(placed.machine.name, age).joinToString(" · "),
                    style = Theme.type.label,
                    color = Theme.colors.tertiary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (!folded) Column(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x14)) { ask() }
    }
}

/** The name of a machine over its sessions, and what keeps it from being current; its page is behind it. */
@Composable
private fun MachineHeader(machine: MachineState, onOpen: () -> Unit) {
    val trouble = machine.status !is Status.Connected
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.open_named, machine.name), onClick = onOpen)
            .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x20, bottom = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(machine.icon), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.secondary)
        Text(
            machine.name,
            Modifier.weight(1f).semantics { heading() },
            style = Theme.type.label,
            color = Theme.colors.secondary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (trouble) {
            Text(rememberState(machine), style = Theme.type.label, color = Theme.colors.tertiary)
            if (machine.status !is Status.Connecting) {
                Icon(painterResource(R.drawable.ic_wifi_off), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
            }
        }
    }
}

/** A computer one works at, or one reached over SSH. */
val MachineState.icon: Int @DrawableRes get() = if (ssh != null) R.drawable.ic_server else R.drawable.ic_laptop

/** What a session does now, or what it is about. */
@Composable
private fun Session.line(): String = when {
    status == SessionStatus.BLOCKED -> stringResource(R.string.mark_waiting)
    !title.isNullOrBlank() -> title.orEmpty()
    status == SessionStatus.WORKING -> stringResource(R.string.mark_working)
    // The folder is the name already unless the user chose one, or the repository says more.
    else -> listOfNotNull(runs(LocalResources.current), place.takeIf { it != name }).joinToString(" · ")
}

/** A session: its agent, its name, what it does, and its mark or age. Pulled aside or held, it offers what can be done with it. */
@Composable
private fun SessionRow(hubs: HubRepository, placed: Placed, commands: Commands, ways: HomeWays, modifier: Modifier = Modifier) {
    val session = placed.session
    val key = placed.key
    var offering by remember { mutableStateOf(false) }
    var renaming by rememberSaveable { mutableStateOf(false) }
    var closing by rememberSaveable { mutableStateOf(false) }
    val pin = SwipeAction(R.drawable.ic_pin, stringResource(if (session.pinned) R.string.unpin else R.string.pin)) {
        commands.send { hubs.pinSession(key, !session.pinned) }
    }.takeIf { placed.machine.controllable }
    // A shell is its terminal already.
    val terminal = SwipeAction(R.drawable.ic_square_terminal, stringResource(R.string.terminal)) { commands.send { ways.terminal(key) } }
        .takeIf { session.agent != null && placed.machine.controllable }
    val changes = SwipeAction(R.drawable.ic_file_diff, stringResource(R.string.changes)) { ways.changes(key) }.takeIf { session.repo != null }
    val rename = SwipeAction(R.drawable.ic_pencil, stringResource(R.string.rename)) { renaming = true }.takeIf { placed.machine.controllable }
    val close = SwipeAction(R.drawable.ic_x, stringResource(R.string.close), danger = true) { closing = true }.takeIf { placed.machine.controllable }
    SwipeRow(listOfNotNull(pin, terminal, changes), listOfNotNull(rename, close), modifier) { row ->
        ListRow(
            title = session.name,
            second = session.line(),
            onClick = { ways.session(key) },
            row,
            mark = session.mark,
            activeAt = session.activeAt,
            strong = true,
            pinned = session.pinned,
            subagents = session.subagents.toInt(),
            onLongClick = stringResource(R.string.offer_actions) to { offering = true },
        ) { AgentTile(session.agent) }
        Menu(offering, onDismiss = { offering = false }) {
            for (action in listOfNotNull(pin, terminal, changes, rename, close)) {
                MenuItem(
                    action.label,
                    onClick = {
                        offering = false
                        action.onClick()
                    },
                    icon = action.icon,
                    danger = action.danger,
                )
            }
        }
    }
    if (renaming) {
        RenameSession(session, onDismiss = { renaming = false }) { name ->
            renaming = false
            commands.send { hubs.renameSession(key, name) }
        }
    }
    if (closing) {
        CloseSession(session.name, session.worktree, onDismiss = { closing = false }) { removeWorktree ->
            closing = false
            commands.send { hubs.closeSession(key, removeWorktree) }
        }
    }
}

/** Working shows as motion, waiting in the attention colour, finished as a dot; everything else is not drawn. */
private val Session.mark: Mark
    get() = when (status) {
        SessionStatus.WORKING -> Mark.Working
        SessionStatus.BLOCKED -> Mark.Waiting
        SessionStatus.DONE -> Mark.Finished
        SessionStatus.IDLE, SessionStatus.UNKNOWN -> Mark.None
    }
