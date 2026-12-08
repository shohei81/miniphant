package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.troubled
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException

/**
 * Sends a screen's commands to a hub. When the hub refuses one, its own
 * explanation ("this device is paired read-only", "no such agent kind") is
 * what the user needs to read, so it goes into the screen's snackbar as is.
 */
class Commands(private val scope: CoroutineScope) {
    val refusals = SnackbarHostState()

    /** True while a command is on its way; forms use it to not send twice. */
    var busy by mutableStateOf(false)
        private set

    fun send(command: suspend () -> Unit) {
        scope.launch {
            busy = true
            try {
                command()
            } catch (e: HubException) {
                refusals.currentSnackbarData?.dismiss()
                // Not awaited: the snackbar stays up long after the command is over.
                scope.launch { refusals.showSnackbar(e.message.orEmpty()) }
            } finally {
                busy = false
            }
        }
    }
}

@Composable
fun rememberCommands(): Commands {
    val scope = rememberCoroutineScope()
    return remember(scope) { Commands(scope) }
}

@Composable
fun BackButton(onBack: () -> Unit) {
    IconButton(onClick = onBack) {
        Icon(painterResource(R.drawable.ic_arrow_back), stringResource(R.string.back))
    }
}

/** A machine's name and connection status above its sessions or bots, with room for one action. */
@Composable
fun MachineHeader(machine: MachineState, action: @Composable () -> Unit = {}) {
    Column {
        HorizontalDivider()
        Row(
            Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(machine.name, style = MaterialTheme.typography.titleMedium)
                Text(
                    machine.describeStatus(LocalResources.current),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (machine.troubled) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
            }
            action()
        }
    }
}

/** Why the controls next to it are disabled. */
@Composable
fun ReadOnlyLine(modifier: Modifier = Modifier) {
    Text(
        stringResource(R.string.read_only),
        modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
fun ConfirmDialog(
    title: String,
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(text) },
        confirmButton = { TextButton(onClick = onConfirm) { Text(confirm) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
