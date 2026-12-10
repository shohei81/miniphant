package dev.miniphant.app.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.miniphant.app.ApprovalKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.troubled
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Approval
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

    /** Asks the hub for something a screen shows; null when the hub refused, which is then on screen instead. */
    suspend fun <T> ask(question: suspend () -> T): T? =
        try {
            question()
        } catch (e: HubException) {
            refuse(e)
            null
        }

    fun send(command: suspend () -> Unit) {
        scope.launch {
            busy = true
            try {
                command()
            } catch (e: HubException) {
                refuse(e)
            } finally {
                busy = false
            }
        }
    }

    /** Shows [problem] where refusals go: something else the user has to read to get on. */
    fun report(problem: String) {
        refusals.currentSnackbarData?.dismiss()
        // Not awaited: the snackbar stays up long after the command is over.
        scope.launch { refusals.showSnackbar(problem) }
    }

    private fun refuse(refusal: HubException) = report(refusal.message.orEmpty())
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

/**
 * Something a bot, or a device, wants to do and may only do once the user
 * allows it. [approval]'s detail is what exactly would be done, so it is
 * shown in full, in a block that scrolls.
 */
@Composable
fun ApprovalCard(
    hubs: HubRepository,
    machine: MachineState,
    approval: Approval,
    commands: Commands,
    modifier: Modifier = Modifier,
) {
    val asker = machine.bots?.find { it.name == approval.bot }?.title
        ?: approval.bot
        ?: stringResource(R.string.approval_from_device)
    val key = ApprovalKey(machine.id, approval.id)
    Card(modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "$asker · ${machine.name}",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(approval.title, style = MaterialTheme.typography.titleMedium)
            if (approval.detail.isNotEmpty()) {
                Surface(
                    Modifier.fillMaxWidth().heightIn(max = 160.dp),
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.surfaceContainerLowest,
                ) {
                    Text(
                        approval.detail,
                        Modifier
                            .verticalScroll(rememberScrollState())
                            .horizontalScroll(rememberScrollState())
                            .padding(12.dp),
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = FontFamily.Monospace,
                    )
                }
            }
            if (machine.readOnly) {
                // As in its notification: what cannot be answered from this phone offers no answers.
                Text(stringResource(R.string.read_only), style = MaterialTheme.typography.bodySmall)
            } else {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                    val enabled = machine.controllable && !commands.busy
                    OutlinedButton(onClick = { commands.send { hubs.decide(key, allow = false) } }, enabled = enabled) {
                        Text(stringResource(R.string.deny))
                    }
                    Button(onClick = { commands.send { hubs.decide(key, allow = true) } }, enabled = enabled) {
                        Text(stringResource(R.string.allow))
                    }
                }
            }
        }
    }
}
