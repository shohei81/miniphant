package dev.miniphant.app.ui

import android.content.res.Resources
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.News
import dev.miniphant.app.R
import dev.miniphant.app.language
import dev.miniphant.app.listed
import dev.miniphant.app.since
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.CircleDevice
import uniffi.mphant_ffi.DeviceInfo
import uniffi.mphant_ffi.DeviceKind
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Joining
import uniffi.mphant_ffi.Sharing

val DeviceKind.icon: Int
    @DrawableRes get() = when (this) {
        DeviceKind.PHONE -> R.drawable.ic_smartphone
        DeviceKind.TABLET -> R.drawable.ic_tablet
        DeviceKind.COMPUTER -> R.drawable.ic_monitor
    }

// ---------------------------------------------------------------- what is told

/** What came about without the user, a card each until it is put away. */
@Composable
fun NewsCards(hubs: HubRepository, untold: List<List<News>>, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
        for (news in untold) {
            ToldCard(
                resources.told(news),
                stringResource(R.string.removed_hint).takeIf { news.first() is News.Removed },
                onClose = { hubs.yours.told(news) },
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}

/** A sentence about something that happened, with [second] under it, until it is put away. */
@Composable
fun ToldCard(text: String?, second: String?, onClose: () -> Unit, modifier: Modifier = Modifier) {
    CardOf(modifier) {
        Row(Modifier.padding(start = Theme.space.x16), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(vertical = Theme.space.x12)) {
                if (text != null) Text(text, style = Theme.type.body)
                if (second != null) Text(second, style = Theme.type.second, color = Theme.colors.secondary)
            }
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onClose, tint = Theme.colors.secondary)
        }
    }
}

private fun Resources.told(news: List<News>): String = when (val first = news.first()) {
    is News.Added -> {
        val machines = listed(news.filterIsInstance<News.Added>().map { it.machine })
        first.by?.let { getQuantityString(R.plurals.added_by, news.size, machines, it) } ?: getQuantityString(R.plurals.added_elsewhere, news.size, machines)
    }
    is News.Removed -> first.by?.let { getString(R.string.removed_by, it) } ?: getString(R.string.removed)
    is News.ShutOut -> shutOut(first)
    is News.Unasked -> error("asked, not told")
}

fun Resources.shutOut(news: News.ShutOut): String =
    news.by?.let { getString(R.string.shut_out_by, news.machine, it) } ?: getString(R.string.shut_out, news.machine)

// ---------------------------------------------------------------- what is asked

/**
 * Whether to join the devices of the user of another one, whose code was just
 * used. Neither answer stands out. Left with the back gesture it is a no: that
 * gives nothing away.
 */
@Composable
fun JoiningSheet(joining: Joining, machine: String?, onJoin: () -> Unit, onDecline: () -> Unit) {
    if (LocalLocked.current) return
    val settled = rememberSettled(joining)
    Sheet(
        title = stringResource(R.string.join_title, joining.from),
        text = LocalResources.current.means(joining),
        onDismiss = { if (settled) onDecline() },
        buttons = {
            PillButton(machine?.let { stringResource(R.string.only_machine, it) } ?: stringResource(R.string.not_now), onDecline, Modifier.weight(1f))
            PillButton(stringResource(R.string.join), { if (settled) onJoin() }, Modifier.weight(1f))
        },
    )
}

/** Who opens which sessions once both are joined. */
private fun Resources.means(joining: Joining): String {
    val theirs = joining.devices + joining.from
    val who = listed(theirs)
    val gets = listed(joining.machines)
    val gives = listed(joining.ourMachines)
    val both = when {
        gives.isEmpty() -> getString(R.string.join_get, gets)
        gets.isEmpty() -> getQuantityString(R.plurals.join_give, theirs.size, who, gives)
        else -> getQuantityString(R.plurals.join_both, theirs.size, who, gives, gets)
    }
    if (joining.ourDevices.isEmpty()) return both
    return getString(R.string.join_ours, both, listed(joining.ourDevices))
}

/** Whether the user's other devices get [machine] too. Put away unanswered, its page still offers it. */
@Composable
fun SharingSheet(hubs: HubRepository, hub: String, machine: String, sharing: Sharing, onDone: () -> Unit) {
    if (LocalLocked.current) return
    val settled = rememberSettled(hub)
    val scope = rememberCoroutineScope()
    var busy by remember(hub) { mutableStateOf(false) }
    var problem by remember(hub) { mutableStateOf<String?>(null) }
    val names = LocalResources.current.listed(sharing.others.map { it.name })
    fun give() {
        if (!settled) return
        busy = true
        problem = null
        scope.launch {
            try {
                hubs.yours.share(hub)
                onDone()
            } catch (e: HubException) {
                problem = e.message
                busy = false
            }
        }
    }
    Sheet(
        title = stringResource(if (sharing.first) R.string.share_first_title else R.string.share_title, machine),
        text = if (sharing.first) stringResource(R.string.share_first_body, machine, names) else names,
        onDismiss = {
            if (settled) {
                hubs.yours.leaveOpen(hub)
                onDone()
            }
        },
        buttons = {
            PillButton(
                stringResource(R.string.only_here),
                {
                    hubs.yours.keepHere(hub)
                    onDone()
                },
                Modifier.weight(1f),
                enabled = !busy,
            )
            PillButton(
                stringResource(R.string.share_give),
                ::give,
                Modifier.weight(1f),
                // Whose devices these are the user has yet to say.
                kind = if (sharing.first) ButtonKind.Default else ButtonKind.Primary,
                enabled = !busy,
            )
        },
        content = problem?.let { { Text(it, style = Theme.type.label, color = Theme.colors.danger) } },
    )
}

// ---------------------------------------------------------------- the pages

/** The user's devices, each with a page of its own behind it. */
@Composable
fun DevicesPage(hubs: HubRepository, onDevice: (String) -> Unit, onAddMachine: () -> Unit, onBack: () -> Unit) {
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val seen = rememberSeen(hubs, machines)
    val commands = rememberCommands()
    var leaving by rememberSaveable { mutableStateOf(false) }
    Page(top = { DetailBar(stringResource(R.string.your_devices), onBack) }, commands = commands) { padding ->
        if (yours.others.isEmpty()) {
            EmptyState(
                stringResource(R.string.only_this_phone),
                Modifier.padding(padding),
                hint = stringResource(R.string.only_this_phone_hint),
                icon = R.drawable.ic_monitor_smartphone,
            ) { PillButton(stringResource(R.string.scan_title), onAddMachine, kind = ButtonKind.Primary, icon = R.drawable.ic_qr_code) }
            return@Page
        }
        Form(padding) {
            val shared = LocalResources.current.listed(yours.machines.map { it.name })
            SettingsGroup(label = null, footer = stringResource(R.string.your_devices_hint, shared).takeIf { shared.isNotEmpty() }) {
                for (device in yours.others) {
                    row { SettingsRow(device.name, icon = device.kind.icon, second = seenText(seen[device.infoId]), onClick = { onDevice(device.id) }) }
                }
            }
            yours.devices.find { it.`this` }?.let { own ->
                SettingsGroup(stringResource(R.string.this_phone)) {
                    row { SettingsRow(own.name, icon = own.kind.icon, second = addedText(own)) }
                    row {
                        SettingsRow(
                            stringResource(R.string.leave),
                            icon = R.drawable.ic_log_out,
                            danger = true,
                            enabled = !commands.busy,
                            onClick = { leaving = true },
                        ) { if (commands.busy) Spinner() }
                    }
                }
            }
        }
    }
    if (leaving) {
        ConfirmDialog(
            title = stringResource(R.string.leave_title),
            text = stringResource(R.string.leave_body),
            confirm = stringResource(R.string.leave_confirm),
            onConfirm = {
                leaving = false
                commands.send { hubs.yours.leave() }
            },
            onDismiss = { leaving = false },
        )
    }
}

/** One of the user's other devices: how it came to be one, when it was there last, and the way to be rid of it. */
@Composable
fun DeviceScreen(hubs: HubRepository, id: String, onBack: () -> Unit) {
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    val machines by hubs.machines.collectAsStateWithLifecycle()
    val device = yours.others.find { it.id == id }
    if (device == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val seen = rememberSeen(hubs, machines)[device.infoId]
    val its = yours.machines.find { it.machineId == device.machine }
    val commands = rememberCommands()
    var removing by rememberSaveable { mutableStateOf(false) }
    Page(top = { DetailBar(device.name, onBack, second = seenText(seen)) }, commands = commands) { padding ->
        Form(padding) {
            val added = addedText(device)
            if (added != null || its != null) {
                SettingsGroup(label = null) {
                    if (added != null) row { SettingsRow(added, icon = device.kind.icon) }
                    if (its != null) row { SettingsRow(stringResource(R.string.its_machine), icon = R.drawable.ic_laptop, value = its.name) }
                }
            }
            SettingsGroup(label = null) {
                row { SettingsRow(stringResource(R.string.remove_everywhere), icon = R.drawable.ic_trash_2, danger = true, onClick = { removing = true }) }
            }
        }
    }
    if (removing) {
        RemoveSheet(
            device,
            its?.name,
            remember(device, yours.devices) { hubs.yours.goesWith(device) },
            onRemove = { keep, itsMachine ->
                removing = false
                commands.send { hubs.yours.remove(device, keep, itsMachine) }
            },
            onDismiss = { removing = false },
        )
    }
}

/** Asks before [device] is removed everywhere, and which of [others], that came in through it, and whether its machine go with it. */
@Composable
private fun RemoveSheet(
    device: CircleDevice,
    machine: String?,
    others: List<CircleDevice>,
    onRemove: (keep: List<String>, itsMachine: Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    var out by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var machineToo by rememberSaveable { mutableStateOf(true) }
    Sheet(
        title = stringResource(R.string.remove_everywhere_title, device.name),
        text = stringResource(R.string.remove_everywhere_body, device.name),
        onDismiss = onDismiss,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.remove_everywhere_confirm),
                { onRemove(others.map { it.id } - out.toSet(), machine != null && machineToo) },
                Modifier.weight(1f),
                kind = ButtonKind.Danger,
            )
        },
        content = if (others.isEmpty() && machine == null) {
            null
        } else {
            {
                Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
                    if (others.isNotEmpty()) {
                        Text(stringResource(R.string.let_these_in), style = Theme.type.second, color = Theme.colors.secondary)
                        SettingsGroup(label = null) {
                            for (other in others) {
                                row {
                                    SwitchRow(
                                        other.name,
                                        other.id !in out,
                                        { out = if (it) out - other.id else out + other.id },
                                        icon = other.kind.icon,
                                        second = other.since?.let { day(it) },
                                    )
                                }
                            }
                        }
                    }
                    if (machine != null) {
                        SettingsGroup(label = null) {
                            row { SwitchRow(stringResource(R.string.its_machine_too), machineToo, { machineToo = it }, icon = R.drawable.ic_laptop, second = machine) }
                        }
                    }
                }
            }
        },
    )
}

/** By which device this one was added, and when. */
@Composable
private fun addedText(device: CircleDevice): String? {
    val by = device.letInBy?.let { stringResource(R.string.let_in_by, it) }
    return listOfNotNull(by, device.since?.let { day(it) }).joinToString(" · ").ifEmpty { null }
}

/** [at] is in seconds since the Unix epoch, as the machines tell it. */
@Composable
private fun day(at: ULong): String = since(at.toLong() * 1000, System.currentTimeMillis(), LocalResources.current.language)

@Composable
private fun seenText(device: DeviceInfo?): String? = when {
    device == null -> null
    device.connected -> stringResource(R.string.machine_connected)
    else -> device.lastSeen?.let { stringResource(R.string.device_seen, day(it)) }
}

/** When each device was last at one of the machines that answer now, by its [CircleDevice.infoId]. */
@Composable
private fun rememberSeen(hubs: HubRepository, machines: List<MachineState>): Map<String, DeviceInfo> {
    val seen = remember { mutableStateMapOf<String, DeviceInfo>() }
    val connected = machines.filter { it.controllable }.map { it.id }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(connected) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val latest = HashMap<String, DeviceInfo>()
            for (machine in connected) {
                try {
                    for (device in hubs.devices(machine)) {
                        latest.merge(device.id ?: continue, device) { one, other -> maxOf(one, other, compareBy({ it.connected }, { it.lastSeen ?: 0uL })) }
                    }
                } catch (_: HubException) {
                    // The others know as much.
                }
            }
            seen.clear()
            seen.putAll(latest)
        }
    }
    return seen
}
