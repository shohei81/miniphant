package dev.miniphant.app.ui

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.ConnectionLog
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.Lock
import dev.miniphant.app.MachineState
import dev.miniphant.app.NewVersions
import dev.miniphant.app.NotificationKind
import dev.miniphant.app.Notifier
import dev.miniphant.app.R
import dev.miniphant.app.SshKey
import dev.miniphant.app.SshKeys
import dev.miniphant.app.language
import dev.miniphant.app.shortFingerprint
import dev.miniphant.app.stepOut
import java.io.IOException
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.SshKeyException
import uniffi.mphant_ffi.protocolVersion

/** What the user is told about, from which machines, and a notification to try. */
@Composable
fun NotificationsPage(habits: Habits, notifier: Notifier, machines: List<MachineState>, onBack: () -> Unit) {
    val context = LocalContext.current
    val silent by habits.silentMachines.flow.collectAsStateWithLifecycle()
    // Android has switches of its own.
    val kinds = rememberAllowed(notifier)
    val allowed = remember(kinds) { NotificationManagerCompat.from(context).areNotificationsEnabled() }
    fun settings(kind: NotificationKind?) = context.startActivity(notifier.settings(kind))
    Page(top = { DetailBar(stringResource(R.string.settings_notifications), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(stringResource(R.string.tell_when)) {
                for ((kind, icon) in listOf(
                    NotificationKind.Waiting to R.drawable.ic_bell_ring,
                    NotificationKind.Finished to R.drawable.ic_circle_check,
                    NotificationKind.Notices to R.drawable.ic_info,
                )) {
                    val setting = kind.setting(habits) ?: continue
                    row {
                        val on by setting.flow.collectAsStateWithLifecycle()
                        // Switched off in Android's settings it can only be switched on there.
                        val refused = allowed && kind !in kinds
                        SwitchRow(
                            stringResource(kind.label),
                            on && !refused,
                            { if (refused) settings(kind) else setting.value = it },
                            icon = icon,
                            second = stringResource(if (refused) R.string.notifications_refused else kind.description),
                        )
                    }
                }
            }
            val shown = NotificationKind.Connection in kinds
            SettingsGroup(stringResource(R.string.connected_label), footer = stringResource(if (shown) R.string.connection_shown_hint else R.string.connection_hidden_hint)) {
                row {
                    SettingsRow(
                        stringResource(R.string.connection_row),
                        icon = R.drawable.ic_bell,
                        value = stringResource(if (shown) R.string.connection_shown else R.string.connection_hidden),
                        onClick = { settings(NotificationKind.Connection) },
                    ) { EndIcon(R.drawable.ic_external_link) }
                }
            }
            if (NotificationKind.Waiting !in kinds) {
                Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
                    FormText(stringResource(if (allowed) R.string.waiting_off else R.string.notifications_off), problem = true)
                    PillButton(
                        stringResource(R.string.open_settings),
                        onClick = { settings(NotificationKind.Waiting.takeIf { allowed }) },
                        Modifier.padding(horizontal = Theme.space.x16),
                        small = true,
                    )
                }
            }
            if (machines.isNotEmpty()) {
                SettingsGroup(stringResource(R.string.notify_from)) {
                    for (machine in machines) {
                        row {
                            SwitchRow(
                                machine.name,
                                machine.id !in silent,
                                { habits.silentMachines.value = if (it) silent - machine.id else silent + machine.id },
                                icon = machine.icon,
                            )
                        }
                    }
                }
            }
            SettingsGroup(label = null) {
                row { SettingsRow(stringResource(R.string.notify_test), icon = R.drawable.ic_send, action = true, enabled = allowed, onClick = notifier::test) }
            }
        }
    }
}

/** Who may open the app, what notifications give away, and the keys of this phone. */
@Composable
fun SecurityPage(habits: Habits, keys: SshKeys, lock: Lock, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val activity = LocalActivity.current
    val locks by habits.locks.flow.collectAsStateWithLifecycle()
    val hides by habits.hidesContent.flow.collectAsStateWithLifecycle()
    val count = keys.keys.collectAsStateWithLifecycle().value.size
    var possible by remember { mutableStateOf(true) }
    LifecycleResumeEffect(Unit) {
        possible = lock.possible
        onPauseOrDispose {}
    }
    val title = stringResource(R.string.app_lock)
    Page(top = { DetailBar(stringResource(R.string.settings_security), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(stringResource(R.string.this_phone)) {
                row {
                    if (possible) {
                        SwitchRow(
                            title,
                            locks,
                            // Asked before either change, so that nobody else makes it.
                            { on -> activity?.let { lock.ask(it, title) { habits.locks.value = on } } },
                            icon = R.drawable.ic_fingerprint,
                            second = stringResource(R.string.app_lock_hint),
                        )
                    } else {
                        SettingsRow(
                            title,
                            icon = R.drawable.ic_fingerprint,
                            second = stringResource(R.string.app_lock_impossible),
                            onClick = { activity?.startActivity(Intent(Settings.ACTION_SECURITY_SETTINGS)) },
                        )
                    }
                }
                row {
                    SwitchRow(
                        stringResource(R.string.hide_content),
                        hides,
                        { habits.hidesContent.value = it },
                        icon = R.drawable.ic_eye_off,
                        second = stringResource(R.string.hide_content_hint),
                    )
                }
            }
            SettingsGroup(stringResource(R.string.connections)) {
                row {
                    SettingsRow(
                        stringResource(R.string.ssh_keys),
                        icon = R.drawable.ic_key_round,
                        second = stringResource(R.string.ssh_keys_hint),
                        value = count.toString(),
                        onClick = { onPage(SettingsPage.SshKeys) },
                    )
                }
            }
        }
    }
}

/** The keys this phone signs in with: the line of each, where it is used, and the way to a new one. */
@Composable
fun SshKeysPage(keys: SshKeys, hubs: HubRepository, machines: List<MachineState>, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val all by keys.keys.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val ownName = stringResource(R.string.ssh_phone_key)
    var adding by remember { mutableStateOf(false) }
    var deleting by rememberSaveable { mutableStateOf<String?>(null) }
    // The line of an imported key shows once it is tapped.
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    Page(
        top = {
            DetailBar(stringResource(R.string.ssh_keys), onBack) {
                IconAction(R.drawable.ic_plus, stringResource(R.string.ssh_key_add), onClick = { adding = true })
                Menu(adding, onDismiss = { adding = false }) {
                    MenuItem(
                        stringResource(R.string.ssh_make_key),
                        onClick = {
                            adding = false
                            scope.launch(Dispatchers.Default) { keys.make(ownName) }
                        },
                        icon = R.drawable.ic_plus,
                    )
                    MenuItem(
                        stringResource(R.string.ssh_import_key),
                        onClick = {
                            adding = false
                            onPage(SettingsPage.ImportKey)
                        },
                        icon = R.drawable.ic_download,
                    )
                }
            }
        },
    ) { padding ->
        if (all.isEmpty()) {
            EmptyState(stringResource(R.string.ssh_keys_none), Modifier.padding(padding), icon = R.drawable.ic_key_round) {
                PillButton(stringResource(R.string.ssh_make_key), onClick = { scope.launch(Dispatchers.Default) { keys.make(ownName) } }, kind = ButtonKind.Primary)
            }
            return@Page
        }
        Form(padding) {
            val used = machines.mapNotNull { machine -> hubs.sshOf(machine.id)?.key?.let { it to machine.name } }.groupBy({ it.first }, { it.second })
            for ((label, some) in listOf(R.string.keys_made to all.filter { it.own }, R.string.keys_imported to all.filter { !it.own })) {
                if (some.isEmpty()) continue
                SettingsGroup(stringResource(label), footer = if (some.first().own) stringResource(R.string.ssh_keys_note) else null, inset = Theme.space.x16) {
                    for (key in some) {
                        row {
                            KeyCard(
                                key,
                                used[key.id].orEmpty(),
                                open = key.own || open == key.id,
                                onOpen = { open = if (open == key.id) null else key.id },
                                onDelete = { deleting = key.id },
                            )
                        }
                    }
                }
            }
        }
    }
    val key = all.find { it.id == deleting } ?: return
    ConfirmDialog(
        title = stringResource(R.string.key_delete),
        text = stringResource(R.string.key_delete_body),
        confirm = stringResource(R.string.delete),
        onConfirm = {
            keys.remove(key.id)
            deleting = null
        },
        onDismiss = { deleting = null },
    )
}

@Composable
private fun KeyCard(key: SshKey, used: List<String>, open: Boolean, onOpen: () -> Unit, onDelete: () -> Unit) {
    val context = LocalContext.current
    Column {
        val value = used.joinToString(", ").ifEmpty { stringResource(R.string.key_unused) }
        SettingsRow(
            nameOf(key),
            icon = R.drawable.ic_key_round,
            second = shortFingerprint(key.fingerprint),
            value = value,
            onClick = if (key.own) null else onOpen,
        ) { if (!key.own) EndIcon(if (open) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right) }
        if (open) {
            Column(
                Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x14),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x10),
            ) {
                Well(key.public, wraps = true, command = false, style = Theme.type.terminal)
                Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                    PillButton(stringResource(R.string.copy), onClick = { context.copy("SSH", key.public) }, Modifier.weight(1f), small = true, icon = R.drawable.ic_copy)
                    PillButton(stringResource(R.string.share), onClick = { context.share(key.public) }, Modifier.weight(1f), small = true, icon = R.drawable.ic_share)
                }
                PillButton(stringResource(R.string.key_delete), onDelete, Modifier.fillMaxWidth(), kind = ButtonKind.Danger, small = true, icon = R.drawable.ic_trash_2)
            }
        }
    }
}

/** The largest private key file that is read; none is near it. */
private const val KEY_BYTES = 64 * 1024

/**
 * Takes a private key made elsewhere, as text or from a file, and its
 * passphrase when it has one. Neither is saved with the activity.
 */
@Composable
fun ImportKeyPage(keys: SshKeys, onBack: () -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var name by rememberSaveable { mutableStateOf("") }
    val private = remember { TextFieldState() }
    val passphrase = remember { TextFieldState() }
    var locked by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val read = withContext(Dispatchers.IO) {
                try {
                    val text = context.contentResolver.openInputStream(uri)?.use { input ->
                        val bytes = ByteArray(KEY_BYTES)
                        var filled = 0
                        while (filled < bytes.size) {
                            val count = input.read(bytes, filled, bytes.size - filled)
                            if (count < 0) break
                            filled += count
                        }
                        String(bytes, 0, filled, Charsets.UTF_8)
                    }
                    val file = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    }
                    text to file
                } catch (_: IOException) {
                    null
                }
            }
            val text = read?.first
            if (text == null) {
                problem = resources.getString(R.string.key_not_a_key)
            } else {
                private.setTextAndPlaceCursorAtEnd(text)
                if (name.isBlank()) name = read.second.orEmpty()
                problem = null
            }
        }
    }
    fun import() {
        busy = true
        problem = null
        scope.launch {
            try {
                val word = passphrase.text.toString().ifEmpty { null }
                withContext(Dispatchers.Default) { keys.import(name.trim().ifEmpty { "SSH" }, private.text.toString().trim() + "\n", word) }
                onBack()
            } catch (e: SshKeyException) {
                if (e is SshKeyException.Locked) locked = true
                problem = resources.getString(
                    when (e) {
                        is SshKeyException.NotAKey -> R.string.key_not_a_key
                        is SshKeyException.Locked -> R.string.key_locked
                        is SshKeyException.WrongPassphrase -> R.string.key_wrong
                        is SshKeyException.Unsupported -> R.string.key_unsupported
                    },
                )
            } finally {
                busy = false
            }
        }
    }
    Page(top = { DetailBar(stringResource(R.string.ssh_import_key), onBack) }, keyboard = true) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
            ) {
                CardOf {
                    Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x14)) {
                        Field(name, { name = it }, stringResource(R.string.key_name))
                        SecretField(private, stringResource(R.string.key_private)) {
                            IconAction(
                                R.drawable.ic_folder_open,
                                stringResource(R.string.key_choose_file),
                                onClick = {
                                    context.stepOut()
                                    choose.launch(arrayOf("*/*"))
                                },
                                tint = Theme.colors.secondary,
                                small = true,
                            )
                        }
                        if (locked) SecretField(passphrase, stringResource(R.string.key_passphrase))
                    }
                }
                problem?.let { FormText(it, problem = true) }
            }
            BottomButton(stringResource(R.string.key_import), enabled = private.text.isNotBlank() && !busy, onClick = ::import)
        }
    }
}

/** What the app is, whose it is, and what helps when something fails. */
@Composable
fun AboutPage(newVersions: NewVersions, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val links = LocalUriHandler.current
    Page(top = { DetailBar(stringResource(R.string.settings_about), onBack) }) { padding ->
        Form(padding) {
            Column(
                Modifier.fillMaxWidth().padding(top = Theme.space.x20),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(painterResource(R.drawable.ic_miniphant), null, Modifier.size(Theme.size.brand), tint = Theme.colors.ink)
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(stringResource(R.string.app_name), style = Theme.type.pageTitle)
                    Text(stringResource(R.string.version_protocol, rememberVersion(), protocolVersion().toInt()), style = Theme.type.second, color = Theme.colors.secondary)
                }
            }
            newVersions.card()?.let { it(Modifier) }
            newVersions.Choices()
            SettingsGroup(label = null, footer = stringResource(R.string.about_marks)) {
                row {
                    SettingsRow(stringResource(R.string.source_code), icon = R.drawable.ic_code_xml, onClick = { links.openUri(SOURCE) }) { EndIcon(R.drawable.ic_external_link) }
                }
                row {
                    val privacy = if (isJapanese()) PRIVACY_JA else PRIVACY
                    SettingsRow(stringResource(R.string.privacy), icon = R.drawable.ic_shield, onClick = { links.openUri(privacy) }) { EndIcon(R.drawable.ic_external_link) }
                }
                row { SettingsRow(stringResource(R.string.licences), icon = R.drawable.ic_scale, onClick = { onPage(SettingsPage.Licences) }) }
                row {
                    SettingsRow(
                        stringResource(R.string.connection_log),
                        icon = R.drawable.ic_logs,
                        second = stringResource(R.string.connection_log_hint),
                        onClick = { onPage(SettingsPage.Log) },
                    )
                }
            }
        }
    }
}

private const val SOURCE = "https://github.com/shohei81/miniphant"
private const val PRIVACY = "https://shohei81.github.io/miniphant/privacy.html"
private const val PRIVACY_JA = "https://shohei81.github.io/miniphant/privacy.ja.html"

private class Work(val name: String, val terms: String, val source: String)

private val works = listOf(
    Work("Miniphant", "Apache-2.0", SOURCE),
    Work("Lucide", "ISC", "https://github.com/lucide-icons/lucide"),
    Work("Simple Icons", "CC0-1.0", "https://github.com/simple-icons/simple-icons"),
    Work("alacritty_terminal", "Apache-2.0", "https://github.com/alacritty/alacritty"),
    Work("AndroidX", "Apache-2.0", "https://github.com/androidx/androidx"),
    Work("aws-lc-rs", "Apache-2.0, ISC, OpenSSL", "https://github.com/aws/aws-lc-rs"),
    Work("curve25519-dalek", "BSD-3-Clause", "https://github.com/dalek-cryptography/curve25519-dalek"),
    Work("ed25519-dalek", "BSD-3-Clause", "https://github.com/dalek-cryptography/curve25519-dalek"),
    Work("JNA", "Apache-2.0", "https://github.com/java-native-access/jna"),
    Work("KaTeX fonts", "OFL-1.1", "https://github.com/KaTeX/katex-fonts"),
    Work("Nerd Fonts", "MIT, Apache-2.0, CC-BY-4.0, OFL-1.1", "https://github.com/ryanoasis/nerd-fonts"),
    Work("Octicons", "MIT", "https://github.com/primer/octicons"),
    Work("RaTeX", "MIT", "https://github.com/erweixin/RaTeX"),
    Work("resvg", "Apache-2.0, MIT", "https://github.com/linebender/resvg"),
    Work("russh", "Apache-2.0", "https://github.com/warp-tech/russh"),
    Work("rustls", "Apache-2.0, ISC, MIT", "https://github.com/rustls/rustls"),
    Work("Tokio", "MIT", "https://github.com/tokio-rs/tokio"),
    Work("UniFFI", "MPL-2.0", "https://github.com/mozilla/uniffi-rs"),
    Work("ZXing", "Apache-2.0", "https://github.com/zxing/zxing"),
)

/** Under which licences the app and what it is made of stand. */
@Composable
fun LicencesPage(onBack: () -> Unit) {
    val links = LocalUriHandler.current
    val resources = LocalResources.current
    // Their terms ask for them to come along.
    val notices = remember {
        listOf(
            "Lucide" to R.raw.lucide_licence,
            "Nerd Fonts" to R.raw.nerd_fonts_licence,
            "Octicons" to R.raw.octicons_licence,
            "curve25519-dalek, ed25519-dalek" to R.raw.bsd_licence,
        ).map { (work, text) -> work to resources.openRawResource(text).bufferedReader().readText().trim() }
    }
    Page(top = { DetailBar(stringResource(R.string.licences), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(label = null, inset = Theme.space.x16) {
                for (work in works) {
                    row { SettingsRow(work.name, second = work.terms, onClick = { links.openUri(work.source) }) { EndIcon(R.drawable.ic_external_link) } }
                }
            }
            for ((work, text) in notices) {
                Column {
                    SectionHeader(work)
                    CardOf { Text(text, Modifier.padding(Theme.space.x16), style = Theme.type.label, color = Theme.colors.secondary) }
                }
            }
        }
    }
}

/** What became of the connections, the latest first, to be sent along with a question. */
@Composable
fun LogPage(log: ConnectionLog, onBack: () -> Unit) {
    val context = LocalContext.current
    val entries by log.entries.collectAsStateWithLifecycle()
    val language = LocalResources.current.language
    val format = remember(language) { DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM, language) }
    Page(
        top = {
            DetailBar(stringResource(R.string.connection_log), onBack, actions = if (entries.isEmpty()) {
                null
            } else {
                {
                    CopyAction(stringResource(R.string.log_copy), large = true) {
                        context.copy("Miniphant", entries.joinToString("\n") { "${format.format(Date(it.at))}  ${it.machine}  ${it.text}" })
                    }
                }
            })
        },
    ) { padding ->
        if (entries.isEmpty()) {
            EmptyState(stringResource(R.string.log_empty), Modifier.padding(padding), icon = R.drawable.ic_logs)
            return@Page
        }
        LazyColumn(Modifier.fillMaxSize().padding(padding), contentPadding = PaddingValues(horizontal = Theme.space.x16, vertical = Theme.space.x8)) {
            items(entries) { entry ->
                Column(Modifier.padding(vertical = Theme.space.x8)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                        Text(entry.machine, Modifier.weight(1f), style = Theme.type.second.copy(fontWeight = FontWeight.SemiBold))
                        Text(format.format(Date(entry.at)), style = Theme.type.label, color = Theme.colors.tertiary)
                    }
                    Text(entry.text, style = Theme.type.label, color = if (entry.failed) Theme.colors.danger else Theme.colors.secondary)
                }
            }
        }
    }
}
