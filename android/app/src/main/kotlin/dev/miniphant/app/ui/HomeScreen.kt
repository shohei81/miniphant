package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.call.Calls
import dev.miniphant.app.waiting

/** The app's top-level destinations. */
enum class HomeTab(@param:StringRes val label: Int, @param:DrawableRes val icon: Int) {
    Sessions(R.string.sessions, R.drawable.ic_terminal),
    Bots(R.string.bots, R.drawable.ic_bubble),

    /** What waits for the user: agents with a question, and approvals. */
    Inbox(R.string.inbox, R.drawable.ic_inbox),
}

/** Everything on the paired machines: its sessions, its bots, and what waits for the user. */
@Composable
fun HomeScreen(
    hubs: HubRepository,
    calls: Calls,
    machines: List<MachineState>,
    tab: HomeTab,
    onTab: (HomeTab) -> Unit,
    onOpenSession: (SessionKey) -> Unit,
    onOpenBot: (BotKey) -> Unit,
    onNewBot: (machineId: String) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onSettings: () -> Unit,
) {
    val commands = rememberCommands()
    Page(
        top = {
            TopBar(stringResource(tab.label)) {
                if (tab == HomeTab.Bots) NewBotAction(machines, onNewBot)
                if (tab != HomeTab.Inbox) {
                    IconAction(R.drawable.ic_sliders, stringResource(R.string.settings), onSettings)
                }
            }
        },
        bottom = { Destinations(tab, onTab, waiting = machines.waiting > 0) },
        commands = commands,
    ) { padding ->
        val named = machines.size > 1
        when {
            machines.isEmpty() -> EmptyState(stringResource(R.string.no_machines_title), Modifier.padding(padding)) {
                PillButton(stringResource(R.string.pair_machine), onClick = { onPair(null) })
            }
            tab == HomeTab.Sessions -> SessionsTab(machines, named, onOpenSession, onPair, padding)
            tab == HomeTab.Bots -> BotsTab(calls, machines, named, onOpenBot, onPair, padding)
            else -> InboxTab(hubs, machines, commands, onOpenSession, onOpenBot, padding)
        }
    }
}

/** Defines a bot. With more than one machine that could have it, asks on which. */
@Composable
private fun NewBotAction(machines: List<MachineState>, onNewBot: (machineId: String) -> Unit) {
    val able = machines.filter { it.controllable }
    var choosing by remember { mutableStateOf(false) }
    Box {
        IconAction(
            R.drawable.ic_plus,
            stringResource(R.string.new_bot),
            onClick = { if (able.size == 1) onNewBot(able.single().id) else choosing = true },
            enabled = able.isNotEmpty(),
        )
        Menu(choosing, onDismiss = { choosing = false }) {
            for (machine in able) {
                MenuItem(
                    stringResource(R.string.new_bot_on, machine.name),
                    onClick = {
                        choosing = false
                        onNewBot(machine.id)
                    },
                )
            }
        }
    }
}

/**
 * The bottom bar. The chosen destination is in ink and heavier, the others
 * recede; no shape marks it. The dot on the Inbox says something waits.
 */
@Composable
private fun Destinations(tab: HomeTab, onTab: (HomeTab) -> Unit, waiting: Boolean) {
    Column(Modifier.background(Theme.colors.background)) {
        Line()
        Row(
            Modifier
                .windowInsetsPadding(
                    WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal),
                )
                .fillMaxWidth()
                .height(Theme.size.bottomBar)
                .selectableGroup(),
        ) {
            for (entry in HomeTab.entries) {
                val selected = entry == tab
                val dotted = waiting && entry == HomeTab.Inbox
                val spoken = stringResource(R.string.mark_waiting)
                val color = if (selected) Theme.colors.ink else Theme.colors.tertiary
                Column(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .selectable(selected, role = Role.Tab, onClick = { onTab(entry) })
                        .then(if (dotted) Modifier.semantics { stateDescription = spoken } else Modifier),
                    verticalArrangement = Arrangement.spacedBy(Theme.space.x2, Alignment.CenterVertically),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Box {
                        Icon(
                            painterResource(entry.icon),
                            contentDescription = null,
                            Modifier.size(Theme.size.destinationIcon),
                            tint = color,
                        )
                        if (dotted) {
                            // Ringed in the background's colour, so that it reads apart from the icon it overlaps.
                            Box(
                                Modifier
                                    .align(Alignment.TopEnd)
                                    .offset(x = Theme.space.x8, y = -Theme.size.dotRing)
                                    .background(Theme.colors.background, CircleShape)
                                    .padding(Theme.size.dotRing),
                            ) {
                                Dot(Theme.colors.attention, size = Theme.size.dot)
                            }
                        }
                    }
                    Text(
                        stringResource(entry.label),
                        style = Theme.type.destination,
                        color = color,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
    }
}
