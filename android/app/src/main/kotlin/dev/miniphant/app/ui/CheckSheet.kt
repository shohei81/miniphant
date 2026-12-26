package dev.miniphant.app.ui

import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.CheckAdvice
import dev.miniphant.app.HubRepository
import dev.miniphant.app.explain
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.checkAdvice
import dev.miniphant.app.hasLocalNetworkAccess
import dev.miniphant.app.reachedBy
import uniffi.mphant_ffi.ConnectionCheck
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Route
import uniffi.mphant_ffi.SshException

/** What a check found, on either way to the machine. */
private sealed interface Found {
    class Reached(val route: Route, val control: Boolean) : Found

    class Unreached(val advice: List<CheckAdvice>, val detail: String) : Found

    /** One sentence says it all. */
    class Refused(val problem: String) : Found
}

/**
 * Connects to [machine] once from the network the phone is on now and says
 * whether that reached its hub, by which route and with what access, or what
 * to check. [onAnswered] hears how many milliseconds an answer took.
 */
@Composable
fun CheckSheet(machine: MachineState, hubs: HubRepository, onAnswered: (Long) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    var round by remember { mutableIntStateOf(0) }
    var found by remember { mutableStateOf<Found?>(null) }
    LaunchedEffect(round) {
        found = null
        val began = SystemClock.elapsedRealtime()
        found = try {
            if (machine.ssh != null) {
                Found.Reached(Route.Ssh, hubs.checkSsh(machine.id))
            } else {
                when (val check = hubs.checkConnection(machine.id)) {
                    is ConnectionCheck.Reached -> Found.Reached(check.route, check.control)
                    is ConnectionCheck.Unreached -> Found.Unreached(
                        checkAdvice(check.hints, check.onlyDirect, context.hasLocalNetworkAccess()),
                        check.detail,
                    )
                }
            }
        } catch (e: HubException) {
            Found.Refused(e.message.orEmpty())
        } catch (e: SshException) {
            Found.Refused(e.explain(resources, machine.ssh.orEmpty().substringAfter('@'), byKey = hubs.sshOf(machine.id)?.key != null))
        }
        if (found is Found.Reached) onAnswered(SystemClock.elapsedRealtime() - began)
    }
    LowerSheet(onDismiss) {
        SheetTitle(
            stringResource(R.string.check_title, machine.name),
            leading = { Icon(painterResource(R.drawable.ic_activity), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.secondary) },
        ) { IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary) }
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            when (val result = found) {
                null -> Loading(stringResource(R.string.check_running, machine.name), rail = Theme.size.none)
                is Found.Refused -> Text(result.problem, style = Theme.type.step, color = Theme.colors.danger)
                is Found.Reached -> Reached(machine, result)
                is Found.Unreached -> Unreached(machine, result.advice, result.detail)
            }
            val advice = (found as? Found.Unreached)?.advice.orEmpty()
            if (CheckAdvice.LocalNetwork in advice) {
                PillButton(
                    stringResource(R.string.open_settings),
                    onClick = {
                        context.startActivity(
                            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                        )
                    },
                    Modifier.fillMaxWidth(),
                )
            }
            PillButton(stringResource(R.string.check_again), { round++ }, Modifier.fillMaxWidth(), enabled = found != null)
        }
    }
}

@Composable
private fun Reached(machine: MachineState, reached: Found.Reached) {
    Text(stringResource(R.string.check_reached, machine.name), style = Theme.type.body, color = Theme.colors.ink)
    Labelled(stringResource(R.string.reached_how)) {
        Well(
            reachedBy(reached.route, LocalResources.current),
            wraps = true,
        )
    }
    Labelled(stringResource(R.string.check_access)) {
        Well(stringResource(if (reached.control) R.string.check_control else R.string.check_read_only), wraps = true)
    }
    Text(stringResource(R.string.check_revoke, machine.name), style = Theme.type.label, color = Theme.colors.secondary)
}

@Composable
private fun Unreached(machine: MachineState, advice: List<CheckAdvice>, detail: String) {
    if (advice == listOf(CheckAdvice.Revoked)) {
        Text(stringResource(R.string.check_revoked, machine.name), style = Theme.type.step, color = Theme.colors.danger)
    } else {
        Text(stringResource(R.string.check_failed, machine.name), style = Theme.type.step, color = Theme.colors.danger)
        for (item in advice) {
            Text(
                "• " + when (item) {
                    CheckAdvice.LocalNetwork -> stringResource(R.string.check_local_network)
                    CheckAdvice.Revoked -> stringResource(R.string.check_revoked, machine.name)
                    CheckAdvice.Outdated -> stringResource(R.string.machine_outdated)
                    CheckAdvice.OtherHub -> stringResource(R.string.check_other_hub)
                    CheckAdvice.HubAwake -> stringResource(R.string.check_hub_awake, machine.name)
                    CheckAdvice.NoRelay -> stringResource(R.string.check_no_relay, machine.name)
                    CheckAdvice.Offline -> stringResource(R.string.check_offline)
                    CheckAdvice.RelayReachable -> stringResource(R.string.check_relay_reachable)
                    CheckAdvice.NotAdmitted -> stringResource(R.string.check_not_admitted, machine.name)
                },
                style = Theme.type.step,
                color = Theme.colors.ink,
            )
        }
    }
    Text(detail, style = Theme.type.label, color = Theme.colors.tertiary)
}
