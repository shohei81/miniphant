package dev.miniphant.app.ui

import android.content.res.Resources
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Habits
import dev.miniphant.app.INSTALL_LINE
import dev.miniphant.app.R
import dev.miniphant.app.SSH_PORT
import dev.miniphant.app.SshKey
import dev.miniphant.app.SshKeys
import dev.miniphant.app.SshShell
import dev.miniphant.app.SshShells
import dev.miniphant.app.SshSignIn
import dev.miniphant.app.ThisPhone
import dev.miniphant.app.explain
import dev.miniphant.app.hostKeyFile
import dev.miniphant.app.numbered
import dev.miniphant.app.shortFingerprint
import dev.miniphant.app.shortHost
import dev.miniphant.app.sshAddress
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.SshException
import uniffi.mphant_ffi.SshJoinListener
import uniffi.mphant_ffi.SshJoined
import uniffi.mphant_ffi.SshStep
import uniffi.mphant_ffi.sshInstallKey
import uniffi.mphant_ffi.sshJoin

/** A machine that let this phone in over SSH, the name the user gives it here, and how it is signed in to. */
class Addition(val joined: SshJoined, val name: String?, val ssh: SshSignIn)

/**
 * Adds a machine by signing in to it over SSH, as [signIn] did before. With
 * [go] what is known already is tried at once. The password is not saved with
 * the activity: after a rotation it has to be entered again, unlike the rest.
 */
@Composable
fun OverSshScreen(
    phone: ThisPhone,
    habits: Habits,
    keys: SshKeys,
    shells: SshShells,
    signIn: SshSignIn?,
    go: Boolean,
    onAdd: (Addition) -> Unit,
    onImportKey: () -> Unit,
    onBack: () -> Unit,
) {
    val form = rememberSaveable(saver = SshForm.saver(habits, signIn)) { SshForm(habits, signIn) }
    val absent = form.absent
    if (absent != null) {
        NoHub(form, absent, phone, habits, keys, shells, onAdd)
        return
    }
    Page(top = { DetailBar(stringResource(R.string.over_ssh), onBack) }, keyboard = true) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) { OverSsh(form, phone, keys, go, onImportKey, onAdd) }
    }
}

/** What the SSH form holds and how far it has come. Nothing of it outlives the page but what is kept on purpose. */
private class SshForm(private val habits: Habits, private val before: SshSignIn?) {
    private val last = habits.lastSsh.value?.let(::sshAddress)
    var host by mutableStateOf(before?.host ?: last?.second.orEmpty())
    var port by mutableStateOf((before?.port ?: last?.third ?: SSH_PORT).toString())
    var user by mutableStateOf(before?.user ?: last?.first.orEmpty())
    var name by mutableStateOf("")
    var byKey by mutableStateOf(before == null || before.key != null)

    /** The key chosen, by its id; null for this phone's own. */
    var key by mutableStateOf(before?.key)
    val password = TextFieldState(before?.password.orEmpty())

    /** The password is used once, to have the machine let the key in. */
    var once by mutableStateOf(before?.password == null)

    var step by mutableStateOf<SshStep?>(null)
    var busy by mutableStateOf(false)
    var problem by mutableStateOf<String?>(null)

    /** The machine has no hub, or one too old, and what signs in to it. */
    var absent by mutableStateOf<Absent?>(null)

    /** A host key nobody gave their word for yet; [HostKey.known] when it took another's place. */
    var question by mutableStateOf<HostKey?>(null)

    val complete: Boolean
        get() = host.isNotBlank() && user.isNotBlank() && port.toIntOrNull() in 1..65535 && (byKey || password.text.isNotEmpty())

    companion object {
        /** Keeps what is written in the form but for the password. */
        fun saver(habits: Habits, before: SshSignIn?) = listSaver<SshForm, Any?>(
            save = { listOf(it.host, it.port, it.user, it.name, it.byKey, it.key, it.once) },
            restore = { saved ->
                SshForm(habits, before).apply {
                    host = saved[0] as String
                    port = saved[1] as String
                    user = saved[2] as String
                    name = saved[3] as String
                    byKey = saved[4] as Boolean
                    key = saved[5] as String?
                    once = saved[6] as Boolean
                }
            },
        )
    }

    class Absent(val signIn: SshSignIn, val old: Boolean)

    class HostKey(val key: String, val fingerprint: String, val known: String?)

    /** Signs in, has the hub started and gets this phone a login; [onAdd] hears of it, or what is in the way is shown. */
    suspend fun connect(phone: ThisPhone, keys: SshKeys, own: String, resources: Resources, onAdd: (Addition) -> Unit) {
        val where = host.trim()
        val port = port.toInt()
        habits.lastSsh.value = "${user.trim()}@$where:$port"
        busy = true
        problem = null
        var byKey = byKey
        try {
            val keyed = if (byKey || once) withContext(Dispatchers.Default) { key?.let(keys::find) ?: keys.own(own) } else null
            var signIn = SshSignIn(where, port, user.trim(), keyed?.id.takeIf { byKey }, if (byKey) null else password.text.toString())
            if (!byKey && keyed != null) {
                val auth = SshAuthOf(keys, signIn)
                step = SshStep.SIGNING_IN
                sshInstallKey(keys.target(signIn), auth, keyed.public)
                signIn = SshSignIn(where, port, user.trim(), keyed.id, null)
                byKey = true
            }
            try {
                val joined = sshJoin(
                    keys.target(signIn),
                    SshAuthOf(keys, signIn),
                    phone.nameOverSsh,
                    phone.kind,
                    object : SshJoinListener {
                        override fun step(step: SshStep) {
                            this@SshForm.step = step
                        }
                    },
                )
                absent = null
                onAdd(Addition(joined, name.trim().ifEmpty { null }, signIn))
            } catch (_: SshException.NoHub) {
                absent = Absent(signIn, old = false)
            } catch (_: SshException.HubTooOld) {
                absent = Absent(signIn, old = true)
            }
        } catch (e: SshException.HostKeyUnknown) {
            question = HostKey(e.hostKey, e.fingerprint, null)
        } catch (e: SshException.HostKeyChanged) {
            question = HostKey(e.hostKey, e.fingerprint, e.known)
        } catch (e: SshException) {
            problem = e.explain(resources, where, byKey)
        } finally {
            busy = false
            step = null
        }
    }

    @Suppress("FunctionName")
    private suspend fun SshAuthOf(keys: SshKeys, signIn: SshSignIn) =
        withContext(Dispatchers.Default) { keys.auth(signIn) } ?: throw SshException.SignInRefused(emptyList())
}

@Composable
private fun OverSsh(form: SshForm, phone: ThisPhone, keys: SshKeys, go: Boolean, onImportKey: () -> Unit, onAdd: (Addition) -> Unit) {
    val scope = rememberCoroutineScope()
    val resources = LocalResources.current
    val ownName = stringResource(R.string.ssh_phone_key)
    var running by remember { mutableStateOf<Job?>(null) }
    val permitted = rememberPermitted()
    fun connect() = permitted {
        running?.cancel()
        running = scope.launch { form.connect(phone, keys, ownName, resources, onAdd) }
    }
    LaunchedEffect(Unit) { if (go && form.complete) connect() }
    val able = !form.busy
    Column(Modifier.fillMaxSize()) {
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
        ) {
            SectionHeader(stringResource(R.string.ssh_server))
            CardOf {
                Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x14)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x10)) {
                        Field(
                            form.host,
                            { form.host = it },
                            stringResource(R.string.ssh_host),
                            Modifier.weight(1f),
                            enabled = able,
                            keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                        )
                        Field(
                            form.port,
                            { form.port = it.filter(Char::isDigit).take(5) },
                            stringResource(R.string.ssh_port),
                            Modifier.width(Theme.size.port),
                            enabled = able,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        )
                    }
                    Field(
                        form.user,
                        { form.user = it },
                        stringResource(R.string.ssh_user),
                        enabled = able,
                        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
                    )
                    Field(
                        form.name,
                        { form.name = it },
                        stringResource(R.string.name_optional),
                        enabled = able,
                        placeholder = shortHost(form.host.trim()).ifEmpty { null },
                    )
                }
            }
            SectionHeader(stringResource(R.string.ssh_sign_in), Modifier.padding(top = Theme.space.x20))
            CardOf {
                Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
                    Segments(listOf(true, false), form.byKey, { if (able) form.byKey = it }) {
                        stringResource(if (it) R.string.ssh_key else R.string.ssh_password)
                    }
                    if (form.byKey) {
                        KeyChoice(form, keys, ownName, able, onImportKey)
                    } else {
                        SecretField(form.password, stringResource(R.string.ssh_password), enabled = able)
                    }
                }
                if (!form.byKey) {
                    Line(Modifier.padding(start = Theme.space.x16))
                    SwitchRow(
                        stringResource(R.string.ssh_install_key),
                        form.once,
                        { form.once = it },
                        second = stringResource(if (form.once) R.string.ssh_install_key_hint else R.string.ssh_keep_password_hint),
                        enabled = able,
                    )
                }
            }
            if (form.byKey) FormText(stringResource(R.string.ssh_key_hint), Modifier.padding(top = Theme.space.x8))
            form.problem?.let { FormText(it, Modifier.padding(top = Theme.space.x12), problem = true) }
        }
        if (form.busy) {
            SshProgress(form)
        } else {
            BottomButton(stringResource(R.string.ssh_connect), enabled = form.complete, onClick = ::connect)
        }
    }
    form.question?.let { asked ->
        HostKeySheet(
            asked,
            form.host.trim(),
            onTrust = {
                keys.trust(form.host.trim(), form.port.toInt(), asked.key)
                form.question = null
                connect()
            },
            onDismiss = { form.question = null },
        )
    }
}

/** How far the connection has come, where the button was. */
@Composable
private fun SshProgress(form: SshForm) {
    Box(
        Modifier.fillMaxWidth().height(Theme.size.topBar + Theme.space.x8),
        contentAlignment = Alignment.CenterStart,
    ) {
        Loading(
            when (form.step) {
                SshStep.SIGNING_IN -> stringResource(R.string.ssh_step_signing_in)
                SshStep.STARTING_HUB -> stringResource(R.string.ssh_step_joining)
                else -> stringResource(R.string.ssh_step_connecting, form.host.trim())
            },
        )
    }
}

/** The key that signs in, with the line a machine needs to let it in. */
@Composable
private fun KeyChoice(form: SshForm, keys: SshKeys, ownName: String, enabled: Boolean, onImport: () -> Unit) {
    val all by keys.keys.collectAsStateWithLifecycle()
    // This phone's key is made when it is first shown.
    LaunchedEffect(all.isEmpty()) { if (all.none { it.own }) withContext(Dispatchers.Default) { keys.own(ownName) } }
    val key: SshKey? = all.find { it.id == form.key } ?: all.find { it.own }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var choosing by remember { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x14), verticalAlignment = Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.ic_key_round), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.secondary)
        Column(Modifier.weight(1f)) {
            Text(key?.let { nameOf(it) } ?: ownName, style = Theme.type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(shortFingerprint(key?.fingerprint.orEmpty()), style = Theme.type.terminal, color = Theme.colors.secondary, maxLines = 1)
        }
        Box {
            PillButton(stringResource(R.string.ssh_key_change), onClick = { choosing = true }, small = true, enabled = enabled)
            Menu(choosing, onDismiss = { choosing = false }) {
                for (other in all) {
                    MenuItem(
                        nameOf(other),
                        onClick = {
                            choosing = false
                            form.key = other.id
                        },
                        second = shortFingerprint(other.fingerprint),
                        icon = R.drawable.ic_key_round,
                        chosen = other.id == key?.id,
                    )
                }
                Line(Modifier.padding(horizontal = Theme.space.x18, vertical = Theme.space.x6))
                MenuItem(
                    stringResource(R.string.ssh_make_key),
                    onClick = {
                        choosing = false
                        scope.launch { form.key = withContext(Dispatchers.Default) { keys.make(ownName) }.id }
                    },
                    icon = R.drawable.ic_plus,
                )
                MenuItem(
                    stringResource(R.string.ssh_import_key),
                    onClick = {
                        choosing = false
                        onImport()
                    },
                    icon = R.drawable.ic_download,
                )
            }
        }
    }
    val line = key?.public.orEmpty()
    Row(
        Modifier.fillMaxWidth().clip(Control).background(Theme.colors.code).padding(start = Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(line, Modifier.weight(1f), style = Theme.type.terminal, maxLines = 1, overflow = TextOverflow.Ellipsis)
        CopyAction(stringResource(R.string.ssh_copy_line)) { context.copy("SSH", line) }
    }
}

/** What a key is called: one made here in the language the app has now, whatever it was when the key was made. */
@Composable
fun nameOf(key: SshKey): String = if (key.own) numbered(stringResource(R.string.ssh_phone_key), key.number) else key.name

/** A server's key that nobody gave their word for: its fingerprint, to be compared. For one that changed, not trusting it is the first choice. */
@Composable
private fun HostKeySheet(asked: SshForm.HostKey, host: String, onTrust: () -> Unit, onDismiss: () -> Unit) {
    val changed = asked.known != null
    val command = "ssh-keygen -lf ${hostKeyFile(asked.key)}"
    LowerSheet(onDismiss) {
        SheetTitle(
            stringResource(if (changed) R.string.host_key_changed_title else R.string.host_key_title),
            leading = {
                Icon(painterResource(R.drawable.ic_shield_alert), null, Modifier.size(Theme.size.rowIcon), tint = if (changed) Theme.colors.danger else Theme.colors.attention)
            },
        )
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x4, bottom = Theme.space.x12)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            Text(
                stringResource(if (changed) R.string.host_key_changed_body else R.string.host_key_body, host),
                style = Theme.type.step,
                color = Theme.colors.secondary,
            )
            Well(asked.key.substringBefore(' ').removePrefix("ssh-").uppercase() + "\n" + asked.fingerprint, wraps = true, command = false)
            Column {
                Text(stringResource(R.string.host_key_where), style = Theme.type.label, color = Theme.colors.secondary)
                Text(breaking(command), Modifier.readAs(command), style = Theme.type.terminal)
            }
            if (changed) {
                PillButton(stringResource(R.string.cancel), onDismiss, Modifier.fillMaxWidth(), kind = ButtonKind.Primary)
                PillButton(stringResource(R.string.host_key_trust_new), onTrust, Modifier.fillMaxWidth(), kind = ButtonKind.Danger)
            } else {
                PillButton(stringResource(R.string.host_key_trust), onTrust, Modifier.fillMaxWidth(), kind = ButtonKind.Primary)
                PillButton(stringResource(R.string.cancel), onDismiss, Modifier.fillMaxWidth())
            }
        }
    }
}

/** The line that installs Miniphant or updates it, to be copied. */
@Composable
fun InstallLine() {
    val context = LocalContext.current
    Row(
        Modifier.fillMaxWidth().clip(Control).background(Theme.colors.code).padding(start = Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(breaking(INSTALL_LINE), Modifier.readAs(INSTALL_LINE).weight(1f).padding(vertical = Theme.space.x10), style = Theme.type.code)
        CopyAction(stringResource(R.string.copy)) { context.copy("Miniphant", INSTALL_LINE) }
    }
}

/** The machine lets this phone in but has no hub, or one too old: that is installed in a terminal, and then it goes on by itself. A terminal is to be had all the same. */
@Composable
private fun NoHub(form: SshForm, absent: SshForm.Absent, phone: ThisPhone, habits: Habits, keys: SshKeys, shells: SshShells, onAdd: (Addition) -> Unit) {
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val ownName = stringResource(R.string.ssh_phone_key)
    var terminal by rememberSaveable { mutableStateOf(false) }
    var installs by rememberSaveable { mutableStateOf(false) }
    val name = form.name.trim().ifEmpty { shortHost(absent.signIn.host) }
    fun connect() {
        scope.launch { form.connect(phone, keys, ownName, resources, onAdd) }
    }
    val installer = SshShell(absent.signIn, INSTALL_LINE)
    val installed = shells[installer]?.detached != null
    LaunchedEffect(installed) {
        if (!installed) return@LaunchedEffect
        shells.close(installer)
        installs = false
        connect()
    }
    if (installs) {
        SshTerminalScreen(shells, habits, installer, name, onBack = { installs = false })
        return
    }
    if (terminal) {
        SshTerminalScreen(shells, habits, SshShell(absent.signIn), name, onBack = { terminal = false })
        return
    }
    BackHandler { form.absent = null }
    Page(
        top = { DetailBar(name, { form.absent = null }, second = stringResource(R.string.ssh_signed_in, absent.signIn.user)) },
    ) { padding: PaddingValues ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x24),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x16, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(painterResource(R.drawable.ic_server), null, Modifier.size(Theme.size.emptyIcon), tint = Theme.colors.tertiary)
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Theme.space.x6)) {
                Text(stringResource(if (absent.old) R.string.hub_old_title else R.string.no_hub_title, name), style = Theme.type.pageTitle, textAlign = TextAlign.Center)
                Text(
                    stringResource(if (absent.old) R.string.hub_old_body else R.string.no_hub_body),
                    Modifier.padding(horizontal = Theme.space.x12),
                    style = Theme.type.step,
                    color = Theme.colors.secondary,
                    textAlign = TextAlign.Center,
                )
            }
            InstallLine()
            if (form.busy) {
                SshProgress(form)
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                    PillButton(
                        stringResource(if (absent.old) R.string.update_now else R.string.agent_install),
                        onClick = { installs = true },
                        Modifier.fillMaxWidth(),
                        kind = ButtonKind.Primary,
                    )
                    PillButton(
                        stringResource(R.string.ssh_terminal_only),
                        onClick = { terminal = true },
                        Modifier.fillMaxWidth(),
                        icon = R.drawable.ic_square_terminal,
                    )
                    PillButton(stringResource(R.string.try_again), ::connect, Modifier.fillMaxWidth(), kind = ButtonKind.Plain)
                }
            }
            form.problem?.let { Text(it, style = Theme.type.label, color = Theme.colors.danger) }
        }
    }
}
