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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import dev.miniphant.app.HubRepository
import dev.miniphant.app.R
import dev.miniphant.app.Turn
import dev.miniphant.app.describeStatus
import dev.miniphant.app.language
import dev.miniphant.app.turnsOf
import java.text.DateFormat
import java.util.Date
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.StepKind
import uniffi.mphant_ffi.durationText

/** Which steps Execution lists. */
private enum class Kinds(@param:StringRes val label: Int, @param:DrawableRes val icon: Int?, vararg val kinds: StepKind) {
    All(R.string.filter_all, null),
    Run(R.string.exec_run, R.drawable.ic_terminal, StepKind.RUN),
    Edit(R.string.exec_edit, R.drawable.ic_file_pen, StepKind.EDIT),
    Read(R.string.exec_read, R.drawable.ic_file_text, StepKind.READ),
    Search(R.string.exec_search, R.drawable.ic_search, StepKind.SEARCH),
    Web(R.string.exec_web, R.drawable.ic_globe, StepKind.WEB),
    Agent(R.string.exec_agent, R.drawable.ic_bot, StepKind.AGENT),
    Other(R.string.exec_other, R.drawable.ic_plug, StepKind.PLAN, StepKind.ASK, StepKind.COMPACT, StepKind.TOOL),
    ;

    fun takes(message: ChatMessage): Boolean = this == All || (message.step?.kind ?: StepKind.TOOL) in kinds
}

/** The kinds that have a chip of their own; the rest are behind a menu. */
private val chips = listOf(Kinds.All, Kinds.Run, Kinds.Edit, Kinds.Read)

/** Everything the agent did in a session: what runs now on top, then turn by turn, the newest first. */
@Composable
fun ExecutionScreen(hubs: HubRepository, session: SessionOf, onSubagent: (String) -> Unit, onBack: () -> Unit) {
    val resources = LocalResources.current
    val (messages, failed) = rememberChat(hubs, session.key, session.current != null && session.machine.connected && session.known?.chat == true, session.atRest)
    var kinds by rememberSaveable { mutableStateOf(Kinds.All) }
    var shown by remember { mutableStateOf<ChatMessage?>(null) }
    val turns = remember(messages, kinds) { turnsOf(messages.orEmpty(), kinds::takes) }
    val asked = messages.orEmpty().askedAbout(session.current?.status == SessionStatus.BLOCKED)
    val running = turns.flatMap { it.steps }.filter { !it.done && it.seq != asked?.seq }
    val count = remember(messages) { turnsOf(messages.orEmpty()) { true }.sumOf { it.steps.size } }
    Page(
        top = {
            DetailBar(
                stringResource(R.string.execution),
                onBack,
                second = listOf(session.name, pluralStringResource(R.plurals.steps_count, count, count)).joinToString(" · "),
            )
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            Filters(kinds) { kinds = it }
            val problem = if (session.machine.connected) failed else session.machine.describeStatus(resources)
            when {
                messages == null && problem == null -> Loading(stringResource(R.string.session_chat_loading))
                messages == null -> if (session.machine.connected) Problem(problem.orEmpty()) else Away(session.machine)
                turns.isEmpty() -> EmptyState(stringResource(if (kinds == Kinds.All) R.string.exec_none else R.string.exec_none_kind), icon = R.drawable.ic_activity) {
                    if (kinds != Kinds.All) PillButton(stringResource(R.string.exec_show_all), { kinds = Kinds.All }, small = true)
                }
                else -> LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x8)) {
                    items(running, key = { "running/${it.seq}" }) { RunsNow(it) { shown = it } }
                    for (turn in turns) {
                        val over = turn.steps - running.toSet()
                        if (over.isEmpty()) continue
                        item(key = "turn/${turn.key}") { TurnHead(turn) }
                        items(over, key = { it.seq.toLong() }) { StepRow(it, waits = it.seq == asked?.seq, onOpen = { shown = it }) }
                    }
                }
            }
        }
    }
    shown?.let { step ->
        StepSheet(
            hubs,
            session.key,
            messages?.find { it.seq == step.seq } ?: step,
            waits = step.seq == asked?.seq,
            session = session,
            onSubagent = onSubagent,
            onDismiss = { shown = null },
        )
    }
}

@Composable
private fun Filters(chosen: Kinds, onChoose: (Kinds) -> Unit) {
    var more by remember { mutableStateOf(false) }
    Row(
        Modifier
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x8)
            .selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
    ) {
        for (kinds in chips) Chip(stringResource(kinds.label), chosen == kinds, { onChoose(kinds) }, icon = kinds.icon)
        Box {
            val other = chosen.takeIf { it !in chips }
            Chip(
                other?.let { stringResource(it.label) },
                selected = other != null,
                onClick = { more = true },
                icon = other?.icon ?: R.drawable.ic_list_filter,
                spoken = if (other == null) stringResource(R.string.exec_filter) else null,
            )
            Menu(more, onDismiss = { more = false }) {
                for (kinds in Kinds.entries - chips.toSet()) {
                    MenuItem(
                        stringResource(kinds.label),
                        onClick = {
                            more = false
                            onChoose(kinds)
                        },
                        icon = kinds.icon,
                        chosen = kinds == chosen,
                    )
                }
            }
        }
    }
}

/** A step that runs, in a panel of its own, with the time it has taken so far. */
@Composable
private fun RunsNow(message: ChatMessage, onOpen: () -> Unit) {
    Panel(Modifier.padding(bottom = Theme.space.x8)) {
        Column(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button, onClickLabel = stringResource(R.string.step_show), onClick = onOpen)
                .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x12, bottom = Theme.space.x14),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x4),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x10), verticalAlignment = Alignment.CenterVertically) {
                Spinner()
                Text(message.did, Modifier.weight(1f), style = Theme.type.step.copy(fontWeight = FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(durationText(rememberElapsed(message).toULong(), isJapanese()), style = Theme.type.label, color = Theme.colors.secondary)
            }
            message.step?.target?.let {
                Text(
                    breaking(it),
                    Modifier.readAs(it).padding(start = Theme.size.spinner + Theme.space.x10),
                    style = Theme.type.code,
                    maxLines = 4,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** What the user said that began the turn, and when. */
@Composable
private fun TurnHead(turn: Turn) {
    val language = LocalResources.current.language
    val time = remember(turn.at, language) { DateFormat.getTimeInstance(DateFormat.SHORT, language).format(Date(turn.at * 1000)) }
    Row(
        Modifier.padding(top = Theme.space.x18, bottom = Theme.space.x4),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            turn.said ?: stringResource(R.string.exec_start),
            Modifier.weight(1f).semantics { heading() },
            style = Theme.type.label.copy(fontWeight = FontWeight.SemiBold),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(time, style = Theme.type.label, color = Theme.colors.secondary)
    }
}
