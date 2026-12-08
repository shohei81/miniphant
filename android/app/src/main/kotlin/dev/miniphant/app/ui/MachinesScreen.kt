package dev.miniphant.app.ui

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.hasLocalNetworkAccess
import dev.miniphant.app.troubled

/** The paired machines: add one, rename one on this phone, pair one again, or remove it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MachinesScreen(
    machines: List<MachineState>,
    onRename: (id: String, localName: String?) -> Unit,
    onRemove: (id: String) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onBack: () -> Unit,
) {
    // Dialogs are kept by machine id so they survive a rotation and close by
    // themselves if the machine goes away.
    var renaming by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.machines)) },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), stringResource(R.string.back))
                    }
                },
                actions = {
                    IconButton(onClick = { onPair(null) }) {
                        Icon(painterResource(R.drawable.ic_add), stringResource(R.string.add_machine))
                    }
                },
            )
        },
    ) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
            if (machines.isEmpty()) {
                item {
                    Text(
                        stringResource(R.string.no_machines_title),
                        Modifier.padding(16.dp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else {
                item(key = "permissions") { DeclinedPermissions() }
            }
            items(machines, key = { it.id }) { machine ->
                MachineRow(
                    machine,
                    onRename = { renaming = machine.id },
                    onPairAgain = { onPair(machine.id) },
                    onRemove = { removing = machine.id },
                )
            }
        }
    }

    machines.find { it.id == renaming }?.let { machine ->
        RenameDialog(
            machine,
            onRename = { name ->
                onRename(machine.id, name)
                renaming = null
            },
            onDismiss = { renaming = null },
        )
    }
    machines.find { it.id == removing }?.let { machine ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.remove_title, machine.name)) },
            text = { Text(stringResource(R.string.remove_body)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        onRemove(machine.id)
                        removing = null
                    },
                ) {
                    Text(stringResource(R.string.remove))
                }
            },
            dismissButton = {
                TextButton(onClick = { removing = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
}

/**
 * A way back for someone who declined a permission prompt after pairing.
 * Both switches live in the system settings, so they are read again on
 * every return to the screen.
 */
@Composable
private fun DeclinedPermissions() {
    val context = LocalContext.current
    var notifications by remember { mutableStateOf(true) }
    var localNetwork by remember { mutableStateOf(true) }
    LifecycleResumeEffect(Unit) {
        notifications = NotificationManagerCompat.from(context).areNotificationsEnabled()
        localNetwork = context.hasLocalNetworkAccess()
        onPauseOrDispose {}
    }
    if (!localNetwork) {
        SettingsCard(
            stringResource(R.string.local_network_off),
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
        )
    }
    if (!notifications) {
        SettingsCard(
            stringResource(R.string.notifications_off),
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName),
        )
    }
}

@Composable
private fun SettingsCard(text: String, settings: Intent) {
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
        Text(
            text,
            Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp),
            style = MaterialTheme.typography.bodyMedium,
        )
        TextButton(onClick = { context.startActivity(settings) }, Modifier.padding(horizontal = 4.dp)) {
            Text(stringResource(R.string.open_settings))
        }
    }
}

@Composable
private fun MachineRow(
    machine: MachineState,
    onRename: () -> Unit,
    onPairAgain: () -> Unit,
    onRemove: () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    ListItem(
        // A machine known by nothing else is already titled with its address.
        overlineContent = if (machine.name != machine.address) {
            { Text(machine.address) }
        } else {
            null
        },
        supportingContent = {
            Text(
                machine.describeStatus(LocalResources.current),
                color = if (machine.troubled) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
        },
        trailingContent = {
            Box {
                IconButton(onClick = { menuOpen = true }) {
                    Icon(
                        painterResource(R.drawable.ic_more_vert),
                        stringResource(R.string.machine_actions, machine.name),
                    )
                }
                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.rename)) },
                        onClick = {
                            menuOpen = false
                            onRename()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.pair_again)) },
                        onClick = {
                            menuOpen = false
                            onPairAgain()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.remove)) },
                        onClick = {
                            menuOpen = false
                            onRemove()
                        },
                    )
                }
            }
        },
    ) {
        Text(machine.name)
    }
}

@Composable
private fun RenameDialog(machine: MachineState, onRename: (String?) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(machine.localName.orEmpty()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.rename_title)) },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text(stringResource(R.string.machine_name)) },
                placeholder = machine.hubName?.let { { Text(it) } },
                supportingText = { Text(stringResource(R.string.rename_hint)) },
                singleLine = true,
            )
        },
        confirmButton = {
            TextButton(onClick = { onRename(name.trim().ifEmpty { null }) }) {
                Text(stringResource(R.string.save))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}
