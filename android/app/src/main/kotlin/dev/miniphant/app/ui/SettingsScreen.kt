package dev.miniphant.app.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Appearance
import dev.miniphant.app.MachineState
import dev.miniphant.app.NotificationKind
import dev.miniphant.app.Notifier
import dev.miniphant.app.R
import dev.miniphant.app.SessionView
import dev.miniphant.app.ThemeChoice
import dev.miniphant.app.describeStatus
import dev.miniphant.app.hasLocalNetworkAccess
import dev.miniphant.app.troubled
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.relayHost

/**
 * How the app looks, the machines it is paired with (add one, rename one on
 * this phone, choose its relay, pair it again, remove it), and the voice
 * each machine's bots are called with.
 */
@Composable
fun SettingsScreen(
    machines: List<MachineState>,
    appearance: Appearance,
    notifier: Notifier,
    onRename: (id: String, localName: String?) -> Unit,
    onRemove: (id: String) -> Unit,
    onRelay: (id: String, host: String?) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onVoice: (id: String) -> Unit,
    onAboutYou: (id: String) -> Unit,
    onConnectors: (id: String) -> Unit,
    onBack: () -> Unit,
) {
    // Dialogs are kept by machine id so they survive a rotation and close by
    // themselves if the machine goes away.
    var renaming by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }
    var relaying by rememberSaveable { mutableStateOf<String?>(null) }
    val declined = declinedPermissions(asked = machines.isNotEmpty())

    Page(top = { DetailBar(stringResource(R.string.settings), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(stringResource(R.string.appearance)) {
                row { SettingsRow(stringResource(R.string.theme)) { ThemeSelect(appearance) } }
                row { UsageSwitch(appearance) }
            }
            SettingsGroup(stringResource(R.string.sessions)) {
                row { SettingsRow(stringResource(R.string.open_sessions_in)) { SessionViewSelect(appearance) } }
            }
            SettingsGroup(stringResource(R.string.machines)) {
                for (machine in machines) {
                    row {
                        MachineRow(
                            machine,
                            onRename = { renaming = machine.id },
                            onRelay = { relaying = machine.id },
                            onPairAgain = { onPair(machine.id) },
                            onRemove = { removing = machine.id },
                        )
                    }
                }
                row {
                    SettingsRow(stringResource(R.string.add_machine)) {
                        PillButton(stringResource(R.string.pair), onClick = { onPair(null) }, small = true)
                    }
                }
            }
            if (machines.isNotEmpty()) {
                SettingsGroup(stringResource(R.string.voice)) {
                    for (machine in machines) {
                        row {
                            SettingsRow(machine.name, second = stringResource(R.string.voice_row)) {
                                PillButton(
                                    stringResource(R.string.voice_set_up),
                                    onClick = { onVoice(machine.id) },
                                    small = true,
                                    spoken = stringResource(R.string.voice_on, machine.name),
                                )
                            }
                        }
                    }
                }
            }
            if (machines.isNotEmpty()) {
                SettingsGroup(stringResource(R.string.connectors)) {
                    for (machine in machines) {
                        row {
                            SettingsRow(machine.name, second = stringResource(R.string.connectors_row)) {
                                PillButton(
                                    stringResource(if (machine.readOnly) R.string.open else R.string.connectors_manage),
                                    onClick = { onConnectors(machine.id) },
                                    small = true,
                                    spoken = stringResource(R.string.connectors_on, machine.name),
                                )
                            }
                        }
                    }
                }
                SettingsGroup(stringResource(R.string.about_you)) {
                    for (machine in machines) {
                        row {
                            SettingsRow(machine.name, second = stringResource(R.string.about_you_row)) {
                                PillButton(
                                    // A read-only phone reads it.
                                    stringResource(if (machine.readOnly) R.string.open else R.string.edit),
                                    onClick = { onAboutYou(machine.id) },
                                    small = true,
                                    spoken = stringResource(R.string.about_you_on, machine.name),
                                )
                            }
                        }
                    }
                }
            }
            if (machines.isNotEmpty()) NotificationsGroup(notifier)
            if (declined.isNotEmpty()) {
                val context = LocalContext.current
                SettingsGroup(stringResource(R.string.permissions)) {
                    for (permission in declined) {
                        row {
                            SettingsRow(stringResource(permission.label), second = stringResource(permission.why)) {
                                PillButton(
                                    stringResource(R.string.open_settings),
                                    onClick = { context.startActivity(permission.settings(context)) },
                                    small = true,
                                )
                            }
                        }
                    }
                }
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
    machines.find { it.id == relaying }?.let { machine ->
        RelayDialog(
            machine,
            onSave = { host ->
                onRelay(machine.id, host)
                relaying = null
            },
            onDismiss = { relaying = null },
        )
    }
    machines.find { it.id == removing }?.let { machine ->
        ConfirmDialog(
            title = stringResource(R.string.remove_title, machine.name),
            text = stringResource(R.string.remove_machine_body),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                onRemove(machine.id)
                removing = null
            },
            onDismiss = { removing = null },
        )
    }
}

/**
 * Each kind of notification, whether it shows, and the way to Android's own
 * switch for it. The switches live in the system settings, so they are read
 * again on every return to the screen.
 */
@Composable
private fun NotificationsGroup(notifier: Notifier) {
    val context = LocalContext.current
    var showing by remember { mutableStateOf(emptySet<NotificationKind>()) }
    LifecycleResumeEffect(Unit) {
        showing = NotificationKind.told.filter(notifier::shows).toSet()
        onPauseOrDispose {}
    }
    SettingsGroup(stringResource(R.string.notifications)) {
        for (kind in NotificationKind.told) {
            row {
                val label = stringResource(kind.label)
                SettingsRow(
                    label,
                    second = stringResource(if (kind in showing) kind.description else R.string.notifications_kind_off),
                ) {
                    PillButton(
                        stringResource(R.string.change),
                        onClick = {
                            context.startActivity(
                                Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                                    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                                    .putExtra(Settings.EXTRA_CHANNEL_ID, kind.channel),
                            )
                        },
                        small = true,
                        spoken = stringResource(R.string.change_named, label),
                    )
                }
            }
        }
    }
}

@Composable
private fun UsageSwitch(appearance: Appearance) {
    val shown by appearance.showsUsage.collectAsStateWithLifecycle()
    SettingsRow(
        stringResource(R.string.usage_limits),
        Modifier.toggleable(shown, role = Role.Switch, onValueChange = appearance::setShowsUsage),
        second = stringResource(R.string.usage_limits_hint),
    ) { Toggle(shown) }
}

@Composable
private fun ThemeSelect(appearance: Appearance) {
    val theme by appearance.theme.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    Select(stringResource(theme.label), expanded = choosing, onExpanded = { choosing = it }) {
        for (choice in ThemeChoice.entries) {
            MenuItem(
                stringResource(choice.label),
                onClick = {
                    choosing = false
                    appearance.setTheme(choice)
                },
            )
        }
    }
}

@Composable
private fun SessionViewSelect(appearance: Appearance) {
    val view by appearance.sessionView.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    Select(stringResource(view.label), expanded = choosing, onExpanded = { choosing = it }) {
        for (choice in SessionView.entries) {
            MenuItem(
                stringResource(choice.label),
                onClick = {
                    choosing = false
                    appearance.setSessionView(choice)
                },
            )
        }
    }
}

/** A permission the app works worse without, and where the user can grant it after all. */
private enum class Declined(
    @param:StringRes val label: Int,
    @param:StringRes val why: Int,
    val settings: (Context) -> Intent,
) {
    LocalNetwork(
        R.string.permission_local_network,
        R.string.local_network_off,
        { Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", it.packageName, null)) },
    ),
    Notifications(
        R.string.permission_notifications,
        R.string.notifications_off,
        { Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, it.packageName) },
    ),
}

/**
 * A way back for someone who declined a permission prompt after pairing;
 * nothing before they were [asked]. Both switches live in the system
 * settings, so they are read again on every return to the screen.
 */
@Composable
private fun declinedPermissions(asked: Boolean): List<Declined> {
    val context = LocalContext.current
    var declined by remember { mutableStateOf(emptyList<Declined>()) }
    LifecycleResumeEffect(asked) {
        declined = if (asked) {
            listOfNotNull(
                Declined.LocalNetwork.takeIf { !context.hasLocalNetworkAccess() },
                Declined.Notifications.takeIf { !NotificationManagerCompat.from(context).areNotificationsEnabled() },
            )
        } else {
            emptyList()
        }
        onPauseOrDispose {}
    }
    return declined
}

@Composable
private fun MachineRow(
    machine: MachineState,
    onRename: () -> Unit,
    onRelay: () -> Unit,
    onPairAgain: () -> Unit,
    onRemove: () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val status = machine.describeStatus(LocalResources.current)
    SettingsRow(
        machine.name,
        // A machine known by nothing else is already named by its address. That it is connected is not said.
        second = listOfNotNull(
            machine.address.takeIf { it != machine.name },
            status.takeIf { machine.status is Status.Connecting },
            (machine.relay ?: machine.hubRelay)?.let { stringResource(R.string.machine_relay, it) },
        ).joinToString(" · ").ifEmpty { null },
        problem = status.takeIf { machine.troubled || machine.status is Status.Retrying },
    ) {
        Box {
            IconAction(
                R.drawable.ic_more,
                stringResource(R.string.actions_for, machine.name),
                onClick = { menuOpen = true },
            )
            Menu(menuOpen, onDismiss = { menuOpen = false }) {
                MenuItem(
                    stringResource(R.string.rename),
                    onClick = {
                        menuOpen = false
                        onRename()
                    },
                )
                MenuItem(
                    stringResource(R.string.relay),
                    onClick = {
                        menuOpen = false
                        onRelay()
                    },
                )
                MenuItem(
                    stringResource(R.string.pair_again),
                    onClick = {
                        menuOpen = false
                        onPairAgain()
                    },
                )
                MenuItem(
                    stringResource(R.string.remove),
                    onClick = {
                        menuOpen = false
                        onRemove()
                    },
                )
            }
        }
    }
}

@Composable
private fun RenameDialog(machine: MachineState, onRename: (String?) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(machine.localName.orEmpty()) }
    Sheet(
        title = stringResource(R.string.rename_title),
        onDismiss = onDismiss,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.save),
                onClick = { onRename(name.trim().ifEmpty { null }) },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
        },
    ) {
        Field(
            value = name,
            onValueChange = { name = it },
            label = stringResource(R.string.machine_name),
            hint = stringResource(R.string.rename_hint),
            placeholder = machine.hubName,
        )
    }
}

/** The relay this phone uses for [machine] when its address does not answer, over the hub's own. */
@Composable
private fun RelayDialog(machine: MachineState, onSave: (String?) -> Unit, onDismiss: () -> Unit) {
    var host by rememberSaveable { mutableStateOf(machine.relay.orEmpty()) }
    var invalid by rememberSaveable { mutableStateOf(false) }
    Sheet(
        title = stringResource(R.string.relay_title, machine.name),
        onDismiss = onDismiss,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.save),
                onClick = {
                    val typed = host.trim()
                    val clean = relayHost(typed)
                    when {
                        typed.isEmpty() -> onSave(null)
                        clean != null -> onSave(clean)
                        else -> invalid = true
                    }
                },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
        },
    ) {
        Field(
            value = host,
            onValueChange = {
                host = it
                invalid = false
            },
            label = stringResource(R.string.relay_host),
            hint = when {
                invalid -> stringResource(R.string.relay_invalid, host.trim())
                machine.hubRelay != null -> stringResource(R.string.relay_hint, machine.hubRelay)
                else -> stringResource(R.string.relay_hint_none)
            },
            placeholder = machine.hubRelay,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        )
    }
}
