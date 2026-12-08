package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.waiting

/** The app's top-level destinations. */
enum class HomeTab(@param:StringRes val label: Int, @param:DrawableRes val icon: Int) {
    Sessions(R.string.sessions, R.drawable.ic_terminal),
    Bots(R.string.bots, R.drawable.ic_bot),

    /** What waits for the user: agents with a question, and approvals. */
    Inbox(R.string.inbox, R.drawable.ic_inbox),
}

/** Everything on the paired machines: its sessions, its bots, and what waits for the user. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    hubs: HubRepository,
    machines: List<MachineState>,
    tab: HomeTab,
    onTab: (HomeTab) -> Unit,
    onOpenSession: (SessionKey) -> Unit,
    onOpenBot: (BotKey) -> Unit,
    onNewBot: (machineId: String) -> Unit,
    onEditBot: (BotKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onMachines: () -> Unit,
) {
    val commands = rememberCommands()
    val waiting = machines.waiting
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(tab.label)) },
                actions = {
                    IconButton(onClick = onMachines) {
                        Icon(painterResource(R.drawable.ic_computer), stringResource(R.string.machines))
                    }
                },
            )
        },
        bottomBar = {
            NavigationBar {
                for (entry in HomeTab.entries) {
                    NavigationBarItem(
                        selected = entry == tab,
                        onClick = { onTab(entry) },
                        icon = {
                            BadgedBox(
                                badge = {
                                    if (entry == HomeTab.Inbox && waiting > 0) Badge { Text(waiting.toString()) }
                                },
                            ) {
                                Icon(painterResource(entry.icon), contentDescription = null)
                            }
                        },
                        label = { Text(stringResource(entry.label)) },
                    )
                }
            }
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        when {
            machines.isEmpty() -> NoMachines(onPair = { onPair(null) }, Modifier.padding(padding))
            tab == HomeTab.Sessions -> SessionsTab(machines, onOpenSession, onPair, padding)
            tab == HomeTab.Bots -> BotsTab(hubs, machines, commands, onOpenBot, onNewBot, onEditBot, padding)
            else -> InboxTab(hubs, machines, commands, onOpenSession, padding)
        }
    }
}

@Composable
private fun NoMachines(onPair: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier.fillMaxSize().padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(stringResource(R.string.no_machines_title), style = MaterialTheme.typography.titleLarge)
        Text(
            stringResource(R.string.no_machines_body),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Button(onClick = onPair) { Text(stringResource(R.string.pair_machine)) }
    }
}
