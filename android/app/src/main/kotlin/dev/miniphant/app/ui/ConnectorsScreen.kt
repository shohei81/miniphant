package dev.miniphant.app.ui

import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SignInKey
import dev.miniphant.app.SignInState
import dev.miniphant.app.SignIns
import dev.miniphant.app.describeStatus
import uniffi.mphant_ffi.Connector
import uniffi.mphant_ffi.ConnectorState
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Status

/**
 * The machine's connectors as it last listed them, asked again whenever the
 * screen comes back to the front (a sign-in in the browser changes them) and
 * after each change made here. Null until the first answer.
 */
@Composable
internal fun rememberConnectors(hubs: HubRepository, machine: MachineState, commands: Commands): Pair<List<Connector>?, () -> Unit> {
    var connectors by remember { mutableStateOf<List<Connector>?>(null) }
    var asked by remember { mutableIntStateOf(0) }
    val connected = machine.status is Status.Connected
    LifecycleResumeEffect(Unit) {
        asked++
        onPauseOrDispose {}
    }
    LaunchedEffect(connected, asked) {
        if (connected) commands.ask { hubs.connectors(machine.id) }?.let { connectors = it }
    }
    return connectors to { asked++ }
}

/** A connector whose keys that are not optional are all in the vault. */
private val Connector.keyed: Boolean get() = secrets.all { it.set || it.optional }

/** What a row says under a connector's name: what it is, unless something about it needs the user. */
@Composable
internal fun Connector.standing(machine: String): String =
    when {
        custom -> stringResource(R.string.connector_custom, machine)
        state == ConnectorState.NEEDS_SIGN_IN && !keyed -> stringResource(R.string.connector_needs_key)
        state == ConnectorState.NEEDS_SIGN_IN -> stringResource(R.string.connector_needs_sign_in)
        state == ConnectorState.FAILING -> stringResource(R.string.connector_failing)
        else -> description
    }

/** The services the bots on [machine] can reach: those in use, then the rest of the catalogue. */
@Composable
fun ConnectorsScreen(hubs: HubRepository, machine: MachineState?, onOpen: (name: String) -> Unit, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val (connectors) = rememberConnectors(hubs, machine, commands)
    Page(
        top = { DetailBar(stringResource(R.string.connectors), onBack, second = machine.name) },
        commands = commands,
    ) { padding ->
        val list = connectors
        when {
            list == null && machine.status !is Status.Connected ->
                Problem(machine.describeStatus(LocalResources.current), Modifier.padding(padding))
            list == null -> Loading(stringResource(R.string.notes_loading), Modifier.padding(padding))
            else -> {
                val (inUse, offered) = list.partition { it.custom || it.state != ConnectorState.NOT_ADDED }
                LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
                    if (machine.readOnly) item { ReadOnlyLine() }
                    item { SectionHeader(stringResource(R.string.connectors_in_use)) }
                    if (inUse.isEmpty()) item { Note(stringResource(R.string.connectors_none)) }
                    items(inUse, key = { "in-use/${it.name}" }) { connector ->
                        ListRow(
                            connector.title,
                            connector.standing(machine.name),
                            onClick = { onOpen(connector.name) },
                            // Only a sign-in or a key waits for the user.
                            mark = if (connector.state == ConnectorState.NEEDS_SIGN_IN) Mark.Waiting else Mark.None,
                        )
                    }
                    if (offered.isNotEmpty()) item { SectionHeader(stringResource(R.string.connectors_catalogue)) }
                    items(offered, key = { "offered/${it.name}" }) { connector ->
                        ListRow(connector.title, connector.description, onClick = { onOpen(connector.name) })
                    }
                }
            }
        }
    }
}

/**
 * One connector: what it is and runs, and, where this phone may change the
 * machine, adding it, the keys it needs, signing in to it, checking that it
 * works, and removing it.
 */
@Composable
fun ConnectorScreen(
    hubs: HubRepository,
    signIns: SignIns,
    machine: MachineState?,
    name: String,
    onBack: () -> Unit,
) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val (connectors, refresh) = rememberConnectors(hubs, machine, commands)
    val connector = connectors?.find { it.name == name }
    var checked by rememberSaveable { mutableStateOf<String?>(null) }
    var checkProblem by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf(false) }
    val context = LocalContext.current
    val resources = LocalResources.current

    // A sign-in that ended well changes what the machine says about the connector.
    val signIn by signIns.current.collectAsStateWithLifecycle()
    LaunchedEffect(signIn) {
        val done = signIn as? SignInState.Done ?: return@LaunchedEffect
        if (done.key == SignInKey(machine.id, name)) {
            signIns.dismiss()
            refresh()
        }
    }

    Page(
        top = { DetailBar(connector?.title ?: name, onBack, second = machine.name) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            if (connector == null) {
                if (connectors == null) Loading(stringResource(R.string.notes_loading), rail = Theme.space.x4)
                return@Form
            }
            FormText(connector.description)
            connector.problem?.let { FormText(it, problem = true) }
            SettingsGroup(null) {
                row { SettingsRow(stringResource(R.string.connector_runs), second = connector.runs) }
                connector.requires?.let { row { SettingsRow(stringResource(R.string.connector_requires), second = it) } }
                connector.source?.let { source ->
                    row {
                        SettingsRow(stringResource(R.string.connector_source), second = source.toUri().host) {
                            PillButton(stringResource(R.string.open), onClick = { context.open(source) }, small = true)
                        }
                    }
                }
            }
            val added = connector.custom || connector.state != ConnectorState.NOT_ADDED
            val able = machine.controllable && !commands.busy
            when {
                machine.readOnly -> FormText(stringResource(R.string.read_only))
                connector.custom -> FormText(stringResource(R.string.connector_custom_body, machine.name))
                !added -> PillButton(
                    stringResource(R.string.connector_add),
                    onClick = {
                        commands.send {
                            hubs.addConnector(machine.id, name)
                            refresh()
                        }
                    },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.Primary,
                    enabled = able,
                )
                else -> {
                    if (connector.secrets.isNotEmpty()) Keys(hubs, machine, connector, commands, onStored = refresh)
                    if (connector.oauth) {
                        SettingsGroup(stringResource(R.string.connector_sign_in)) {
                            row {
                                SettingsRow(
                                    stringResource(if (connector.signedIn) R.string.connector_signed_in else R.string.connector_not_signed_in),
                                    second = if (connector.keyed) null else stringResource(R.string.connector_keys_first),
                                ) {
                                    PillButton(
                                        stringResource(if (connector.signedIn) R.string.connector_sign_in_again else R.string.connector_sign_in_button),
                                        onClick = { signIns.start(SignInKey(machine.id, name), connector.title) },
                                        small = true,
                                        kind = if (connector.signedIn) ButtonKind.Default else ButtonKind.Primary,
                                        enabled = able && connector.keyed,
                                    )
                                }
                            }
                        }
                    }
                    SettingsGroup(null) {
                        row {
                            SettingsRow(
                                stringResource(R.string.connector_check),
                                second = checked ?: stringResource(R.string.connector_check_hint),
                                problem = checkProblem,
                            ) {
                                PillButton(
                                    stringResource(R.string.connector_check_button),
                                    onClick = {
                                        checked = null
                                        checkProblem = null
                                        commands.send {
                                            checked = resources.getString(R.string.connector_checking)
                                            try {
                                                hubs.checkConnector(machine.id, name)
                                                checked = resources.getString(R.string.connector_works)
                                            } catch (e: HubException) {
                                                checked = null
                                                checkProblem = e.message
                                            }
                                            refresh()
                                        }
                                    },
                                    small = true,
                                    enabled = able,
                                )
                            }
                        }
                        row {
                            SettingsRow(stringResource(R.string.connector_remove), second = stringResource(R.string.connector_remove_hint)) {
                                PillButton(stringResource(R.string.remove), onClick = { removing = true }, small = true, enabled = able)
                            }
                        }
                    }
                }
            }
        }
    }

    if (removing && connector != null) {
        var forget by rememberSaveable { mutableStateOf(false) }
        Sheet(
            title = stringResource(R.string.remove_title, connector.title),
            onDismiss = { removing = false },
            text = stringResource(R.string.connector_remove_body, machine.name),
            buttons = {
                PillButton(stringResource(R.string.cancel), { removing = false }, Modifier.weight(1f))
                PillButton(
                    stringResource(R.string.remove),
                    onClick = {
                        removing = false
                        commands.send {
                            hubs.removeConnector(machine.id, name, forget)
                            refresh()
                        }
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Danger,
                )
            },
        ) {
            SettingsGroup(null) {
                row {
                    SettingsRow(
                        stringResource(R.string.connector_forget),
                        Modifier.toggleable(forget, role = Role.Switch, onValueChange = { forget = it }),
                        second = stringResource(R.string.connector_forget_hint),
                    ) { Toggle(forget) }
                }
            }
        }
    }
}

/**
 * The keys a connector asks for, each typed once into the machine's vault
 * and never shown again: a stored one says so and can be replaced.
 */
@Composable
private fun Keys(hubs: HubRepository, machine: MachineState, connector: Connector, commands: Commands, onStored: () -> Unit) {
    val context = LocalContext.current
    // Typed keys stay out of saved state, like every secret.
    val fields = remember(connector.name) { connector.secrets.associate { it.key to TextFieldState() } }
    for (secret in connector.secrets) {
        val state = fields.getValue(secret.key)
        SecretField(
            state = state,
            label = secret.label + if (secret.optional) stringResource(R.string.connector_optional) else "",
            hint = listOfNotNull(
                secret.help,
                stringResource(R.string.connector_key_stored, machine.name).takeIf { secret.set },
            ).joinToString(" "),
        )
        secret.link?.let { link ->
            PillButton(stringResource(R.string.connector_get_key), onClick = { context.open(link) }, kind = ButtonKind.Plain, small = true)
        }
    }
    PillButton(
        stringResource(R.string.connector_store_keys),
        onClick = {
            commands.send {
                for (secret in connector.secrets) {
                    val state = fields.getValue(secret.key)
                    val typed = state.text.toString().trim()
                    if (typed.isEmpty()) continue
                    hubs.setConnectorSecret(machine.id, connector.name, secret.key, typed)
                    state.clearText()
                }
                onStored()
            }
        },
        Modifier.fillMaxWidth(),
        enabled = machine.controllable && !commands.busy && fields.values.any { it.text.isNotBlank() },
    )
}

/** What a sign-in in the browser shows over the app while it is under way, and why it failed. */
@Composable
fun SignInSheet(signIns: SignIns) {
    val state by signIns.current.collectAsStateWithLifecycle()
    when (val current = state) {
        null, is SignInState.Done -> {}

        is SignInState.Starting -> Sheet(
            title = stringResource(R.string.sign_in_title, current.title),
            onDismiss = {},
            buttons = { PillButton(stringResource(R.string.cancel), signIns::cancel, Modifier.weight(1f)) },
        ) { Loading(stringResource(R.string.notes_loading), rail = Theme.size.none) }

        is SignInState.Waiting -> {
            var address by rememberSaveable(current.key) { mutableStateOf("") }
            val code = current.code
            Sheet(
                title = stringResource(R.string.sign_in_title, current.title),
                onDismiss = {},
                text = stringResource(
                    when {
                        code != null -> R.string.sign_in_code
                        current.listens -> R.string.sign_in_comes_back
                        else -> R.string.sign_in_paste
                    },
                ),
                buttons = {
                    PillButton(stringResource(R.string.cancel), signIns::cancel, Modifier.weight(1f))
                    if (code != null) {
                        PillButton(stringResource(R.string.sign_in_open_again), signIns::reopen, Modifier.weight(1f))
                    } else {
                        PillButton(
                            stringResource(R.string.sign_in_use_address),
                            onClick = { signIns.paste(address) },
                            Modifier.weight(1f),
                            kind = ButtonKind.Primary,
                            enabled = address.isNotBlank(),
                        )
                    }
                },
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                    if (code != null) {
                        Well(code)
                    } else {
                        Field(
                            value = address,
                            onValueChange = { address = it },
                            label = stringResource(R.string.sign_in_address),
                            hint = stringResource(R.string.sign_in_address_hint),
                        )
                        current.problem?.let { FormText(it, problem = true) }
                        PillButton(stringResource(R.string.sign_in_open_again), signIns::reopen, kind = ButtonKind.Plain, small = true)
                    }
                }
            }
        }

        is SignInState.Failed -> Sheet(
            title = stringResource(R.string.sign_in_failed, current.title),
            onDismiss = signIns::dismiss,
            buttons = { PillButton(stringResource(R.string.close), signIns::dismiss, Modifier.weight(1f)) },
        ) { FormText(current.problem, problem = true) }
    }
}

private fun Context.open(link: String) =
    startActivity(Intent(Intent.ACTION_VIEW, link.toUri()))
