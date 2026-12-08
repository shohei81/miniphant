package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.kind

/** The app's two top-level destinations. */
enum class HomeTab(@param:StringRes val label: Int) {
    Sessions(R.string.sessions),
    Bots(R.string.bots),
}

/** Everything on the paired machines, as sessions or as bots. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    hubs: HubRepository,
    machines: List<MachineState>,
    tab: HomeTab,
    onTab: (HomeTab) -> Unit,
    onOpenSession: (SessionKey) -> Unit,
    onOpenBot: (machineId: String, bot: String) -> Unit,
    onNewBot: (machineId: String) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onMachines: () -> Unit,
) {
    val commands = rememberCommands()
    val waiting = machines.sumOf { machine -> machine.sessions.count { it.kind == SessionStatus.Blocked } }
    Scaffold(
        topBar = {
            Column {
                TopAppBar(
                    title = { Text(stringResource(R.string.app_name)) },
                    actions = {
                        IconButton(onClick = onMachines) {
                            Icon(painterResource(R.drawable.ic_computer), stringResource(R.string.machines))
                        }
                    },
                )
                PrimaryTabRow(selectedTabIndex = tab.ordinal) {
                    for (entry in HomeTab.entries) {
                        Tab(
                            selected = entry == tab,
                            onClick = { onTab(entry) },
                            text = {
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(stringResource(entry.label))
                                    // Seen from the bots tab as well: someone is waiting.
                                    if (entry == HomeTab.Sessions && waiting > 0) Badge { Text(waiting.toString()) }
                                }
                            },
                        )
                    }
                }
            }
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        when {
            machines.isEmpty() -> NoMachines(onPair = { onPair(null) }, Modifier.padding(padding))
            tab == HomeTab.Sessions -> SessionsTab(machines, onOpenSession, onPair, padding)
            else -> BotsTab(hubs, machines, commands, onOpenBot, onNewBot, padding)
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
