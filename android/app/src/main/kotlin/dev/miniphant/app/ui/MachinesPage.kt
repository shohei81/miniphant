package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.Came
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.Updates
import dev.miniphant.app.agentName
import dev.miniphant.app.name
import dev.miniphant.app.state
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.EngineUsage
import uniffi.mphant_ffi.HubException

/** The machines, a card for each, and the button that adds one. */
@Composable
fun MachineCards(hubs: HubRepository, updates: Updates, machines: List<MachineState>, ways: HomeWays, padding: PaddingValues) {
    val usage = rememberUsage(hubs, machines)
    val arrived = rememberArrived(hubs)
    val update by updates.state.collectAsStateWithLifecycle()
    Column(Modifier.fillMaxSize().padding(padding)) {
        LazyColumn(
            Modifier.weight(1f),
            contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x8),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            update?.let { item(key = "update") { UpdateCard(updates, it) } }
            items(arrived.entries.toList(), key = { "arrived/${it.key}" }) { (from, came) -> ArrivedCard(hubs, from, came) }
            items(machines, key = { it.id }) { machine ->
                MachineCard(machine, usage[machine.id].orEmpty(), { hubs.setOn(machine.id, it) }) { ways.machine(machine.id) }
            }
        }
        PillButton(
            stringResource(R.string.add_machine),
            ways.addMachine,
            Modifier.fillMaxWidth().padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
            kind = ButtonKind.Primary,
            icon = R.drawable.ic_plus,
        )
    }
}

/**
 * The machines that came along after the page that lists them was left, by
 * the one that brought them, until the user has put their card away: nothing
 * is added in silence.
 */
@Composable
fun rememberArrived(hubs: HubRepository): Map<String, List<Came>> {
    val along by hubs.cameAlong.collectAsStateWithLifecycle()
    return remember(along) {
        along.mapValues { (_, came) -> came.filter { it.id != null && !it.told } }.filterValues { it.isNotEmpty() }
    }
}

/** Names the machines that [from] brought along. */
@Composable
fun ArrivedCard(hubs: HubRepository, from: String, came: List<Came>, modifier: Modifier = Modifier) {
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val names = came.map { new -> machines.find { it.id == new.id }?.name ?: new.name }
    CardOf(modifier) {
        Row(Modifier.padding(start = Theme.space.x16), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(vertical = Theme.space.x12)) {
                machines.find { it.id == from }?.let { Text(stringResource(R.string.came_along, it.name), style = Theme.type.body) }
                Text(names.joinToString(stringResource(R.string.list_comma)), style = Theme.type.second, color = Theme.colors.secondary)
            }
            IconAction(R.drawable.ic_x, stringResource(R.string.close), { hubs.told(from) }, tint = Theme.colors.secondary)
        }
    }
}

/** A machine: how it is reached, its sessions, what its agents have used, and the switch that leaves it out. Its page is behind it. */
@Composable
private fun MachineCard(machine: MachineState, usage: List<EngineUsage>, onSwitch: (Boolean) -> Unit, onOpen: () -> Unit) {
    val haptics = LocalHapticFeedback.current
    val shows = stringResource(R.string.machine_shown, machine.name)
    CardOf(Modifier.clip(PanelShape).clickable(role = Role.Button, onClick = onOpen)) {
        Row(
            Modifier.padding(start = Theme.space.x16),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(machine.icon), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.ink)
            Text(machine.name, Modifier.weight(1f), style = Theme.type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Box(
                Modifier
                    .toggleable(machine.on, role = Role.Switch) {
                        haptics.performHapticFeedback(if (it) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
                        onSwitch(it)
                    }
                    .semantics { contentDescription = shows }
                    .padding(start = Theme.space.x12, end = Theme.space.x16, top = Theme.space.x12, bottom = Theme.space.x8),
            ) { Toggle(machine.on) }
        }
        Row(
            Modifier.padding(start = Theme.space.x48, end = Theme.space.x16, bottom = Theme.space.x16),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (machine.on) Dot(if (machine.connected) Theme.colors.added else Theme.colors.tertiary)
            val sessions = machine.sessions.size
            Text(
                listOfNotNull(
                    machine.state(LocalResources.current),
                    if (machine.connected) pluralStringResource(R.plurals.sessions_count, sessions, sessions) else null,
                ).joinToString(" · "),
                style = Theme.type.second,
                color = Theme.colors.secondary,
            )
        }
        if (usage.isNotEmpty()) UsageBars(usage)
    }
}

/** How much of each agent's usage windows is used, a thin bar for each. */
@Composable
private fun UsageBars(engines: List<EngineUsage>) {
    val resources = LocalResources.current
    Column(
        Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x16),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
    ) {
        for (engine in engines) {
            for ((at, window) in engine.windows.withIndex()) {
                val used = window.usedPercent.toInt().coerceAtMost(100)
                val name = window.name(resources)
                val spoken = listOf(agentName(engine.engine), name, stringResource(R.string.usage_used, used)).joinToString(", ")
                Row(
                    Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = spoken },
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.width(Theme.size.rowIcon), contentAlignment = Alignment.Center) { if (at == 0) AgentMark(engine.engine) }
                    Text(name, Modifier.textWidth(Theme.size.window), style = Theme.type.label, color = Theme.colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Box(Modifier.weight(1f).height(Theme.size.bar).clip(Round).background(Theme.colors.fillPressed)) {
                        Box(Modifier.fillMaxWidth(used / 100f).fillMaxHeight().clip(Round).background(Theme.colors.secondary))
                    }
                    Text(
                        stringResource(R.string.percent, used),
                        Modifier.textWidth(Theme.size.percent),
                        style = Theme.type.label,
                        color = Theme.colors.secondary,
                        textAlign = TextAlign.End,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

private const val USAGE_EVERY_MS = 60_000L

/** What each connected machine said of its agents' usage windows, asked again each minute while the app is in front. */
@Composable
private fun rememberUsage(hubs: HubRepository, machines: List<MachineState>): Map<String, List<EngineUsage>> {
    val usage = remember { mutableStateMapOf<String, List<EngineUsage>>() }
    val connected = machines.filter { it.connected }.map { it.id }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(connected) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                for (id in connected) {
                    try {
                        usage[id] = hubs.usage(id)
                    } catch (_: HubException) {
                        // Kept as it was; asked again in a minute.
                    }
                }
                delay(USAGE_EVERY_MS)
            }
        }
    }
    return usage.filterKeys { it in connected }
}
