package dev.miniphant.app.ui

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.CheckAdvice
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.checkAdvice
import dev.miniphant.app.hasLocalNetworkAccess
import uniffi.mphant_ffi.ConnectionCheck
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Route

/**
 * Connects to [machine] once from the network the phone is on now and says
 * whether that reached the paired hub, by which route and with what access,
 * or what to check. A new check starts with [check] on opening and on
 * Check again.
 */
@Composable
fun CheckSheet(machine: MachineState, check: suspend () -> ConnectionCheck, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var round by remember { mutableIntStateOf(0) }
    var found by remember { mutableStateOf<ConnectionCheck?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(round) {
        found = null
        failure = null
        try {
            found = check()
        } catch (e: HubException) {
            failure = e.message
        }
    }
    val done = found != null || failure != null
    Sheet(
        title = stringResource(R.string.check_title, machine.name),
        onDismiss = onDismiss,
        buttons = {
            PillButton(stringResource(R.string.check_again), { round++ }, Modifier.weight(1f), enabled = done)
            PillButton(stringResource(R.string.close), onDismiss, Modifier.weight(1f), kind = ButtonKind.Primary)
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
            val result = found
            val refused = failure
            when {
                refused != null -> FormText(refused, problem = true)
                result == null -> Row(
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Spinner()
                    Text(
                        stringResource(R.string.check_running, machine.name),
                        style = Theme.type.second,
                        color = Theme.colors.secondary,
                    )
                }
                result is ConnectionCheck.Reached -> Reached(machine, result)
                result is ConnectionCheck.Unreached -> {
                    val advice = checkAdvice(
                        result.hints,
                        result.directUnanswered,
                        context.hasLocalNetworkAccess(),
                        machine.address,
                    )
                    Unreached(machine, advice, result.detail)
                    if (CheckAdvice.LocalNetwork in advice) {
                        PillButton(
                            stringResource(R.string.open_settings),
                            onClick = {
                                context.startActivity(
                                    Intent(
                                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                        Uri.fromParts("package", context.packageName, null),
                                    ),
                                )
                            },
                            small = true,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Reached(machine: MachineState, reached: ConnectionCheck.Reached) {
    Text(stringResource(R.string.check_reached, machine.name), style = Theme.type.body, color = Theme.colors.ink)
    Labelled(stringResource(R.string.check_route)) {
        Well(
            when (reached.route) {
                Route.RELAY -> stringResource(R.string.check_route_relay, machine.relay ?: machine.hubRelay.orEmpty())
                else -> stringResource(R.string.check_route_direct, machine.address)
            },
            wraps = true,
        )
    }
    Labelled(stringResource(R.string.check_access)) {
        Well(stringResource(if (reached.control) R.string.check_control else R.string.check_read_only), wraps = true)
    }
    FormText(stringResource(R.string.check_revoke, machine.name))
}

@Composable
private fun Unreached(machine: MachineState, advice: List<CheckAdvice>, detail: String) {
    val relay = machine.relay ?: machine.hubRelay.orEmpty()
    if (advice == listOf(CheckAdvice.Revoked)) {
        FormText(stringResource(R.string.check_revoked, machine.name), problem = true)
    } else {
        FormText(stringResource(R.string.check_failed, machine.name), problem = true)
        for (item in advice) {
            Text(
                "• " + when (item) {
                    CheckAdvice.LocalNetwork -> stringResource(R.string.check_local_network)
                    CheckAdvice.Revoked -> stringResource(R.string.check_revoked, machine.name)
                    CheckAdvice.OtherHub -> stringResource(R.string.check_other_hub, machine.address)
                    CheckAdvice.HubAwake -> stringResource(R.string.check_hub_awake, machine.name)
                    CheckAdvice.NoRelay -> stringResource(R.string.check_no_relay)
                    CheckAdvice.RelayReachable -> stringResource(R.string.check_relay_reachable, relay)
                    CheckAdvice.HubOnRelay -> stringResource(R.string.check_hub_on_relay, machine.name)
                    CheckAdvice.NotAdmitted -> stringResource(R.string.check_not_admitted, machine.name)
                    CheckAdvice.RelayBusy -> stringResource(R.string.check_relay_busy)
                },
                style = Theme.type.body,
                color = Theme.colors.ink,
            )
        }
    }
    Note(detail, rail = Theme.space.x4)
}
