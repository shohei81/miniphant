package dev.miniphant.app.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.NewVersions
import dev.miniphant.app.News
import dev.miniphant.app.R
import dev.miniphant.app.openAppSettings
import dev.miniphant.app.permissionsToRequestOnPairing
import dev.miniphant.app.state
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.EnrollException
import uniffi.mphant_ffi.LinkException
import uniffi.mphant_ffi.invitationMachineId

/** What keeps a code or a link from leading to a machine. */
private enum class Trouble(@param:DrawableRes val icon: Int, @param:StringRes val title: Int, @param:StringRes val body: Int) {
    Foreign(R.drawable.ic_qr_code, R.string.foreign_title, R.string.finder_hint),
    Used(R.drawable.ic_clock, R.string.code_used_title, R.string.code_used_body),
    TooOld(R.drawable.ic_download, R.string.hub_old_there, R.string.code_old_body),
    PhoneTooOld(R.drawable.ic_download, R.string.phone_old_title, R.string.phone_old_body),
    Unreachable(R.drawable.ic_wifi_off, R.string.unreachable_title, R.string.unreachable_body),
    NotLetIn(R.drawable.ic_shield_alert, R.string.not_let_in, R.string.code_used_body),
    NoCamera(R.drawable.ic_camera, R.string.camera_denied_title, R.string.camera_denied_body),
}

private val LinkException.trouble: Trouble
    get() = when (this) {
        is LinkException.Old -> Trouble.TooOld
        is LinkException.Newer -> Trouble.PhoneTooOld
        else -> Trouble.Foreign
    }

/** Where the page is. A link lets its reader in, so nothing of this is saved with the activity. */
private sealed interface Stage {
    data object Start : Stage

    /** A link that came from outside the app: nothing is done with it before the user says so. */
    class Offered(val link: String) : Stage

    data object Connecting : Stage

    /** [link] is tried again where that may help; [reason] is what the machine said. */
    class Failed(val trouble: Trouble, val link: String? = null, val reason: String? = null) : Stage
}

/**
 * Adds a machine with the code it shows, or the link of that code. The camera,
 * and the question whether it may be used, wait for *Scan*. A machine reached
 * over SSH has a page of its own.
 */
@Composable
fun AddMachineScreen(
    hubs: HubRepository,
    newVersions: NewVersions,
    /** The link the app was opened with, until [onOfferedShown]. */
    offered: String?,
    onOfferedShown: () -> Unit,
    onConnected: (String) -> Unit,
    onSsh: () -> Unit,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val permitted = rememberPermitted()
    val hasCamera = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    var stage by remember { mutableStateOf<Stage>(Stage.Start) }
    var scanning by rememberSaveable { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        scanning = granted
        stage = if (granted) Stage.Start else Stage.Failed(Trouble.NoCamera)
    }

    fun connect(link: String) = permitted {
        stage = Stage.Connecting
        scope.launch {
            try {
                onConnected(hubs.enroll(link))
            } catch (e: EnrollException) {
                stage = when (e) {
                    is EnrollException.Link -> Stage.Failed(e.link.trouble)
                    is EnrollException.Used -> Stage.Failed(Trouble.Used)
                    is EnrollException.Unreachable -> Stage.Failed(Trouble.Unreachable, link)
                    is EnrollException.HubTooOld -> Stage.Failed(Trouble.TooOld)
                    is EnrollException.Failed -> Stage.Failed(Trouble.NotLetIn, reason = e.reason)
                }
            }
        }
    }

    /** What is wrong with [text] as an invitation, if anything. */
    fun troubleWith(text: String): Trouble? = try {
        invitationMachineId(text)
        null
    } catch (e: LinkException) {
        e.trouble
    }

    fun paste() {
        scope.launch {
            val pasted = clipboard.getClipEntry()?.clipData?.getItemAt(0)?.text?.toString().orEmpty().trim()
            val trouble = troubleWith(pasted)
            if (trouble == null) connect(pasted) else stage = Stage.Failed(trouble)
        }
    }

    LaunchedEffect(offered) {
        if (offered == null) return@LaunchedEffect
        scanning = false
        stage = troubleWith(offered)?.let { Stage.Failed(it) } ?: Stage.Offered(offered)
        onOfferedShown()
    }

    if (scanning) {
        BackHandler { scanning = false }
        Finder(
            onCode = { text ->
                // The next picture of the camera may bring the same code before this page is gone.
                if (!scanning) return@Finder true
                val trouble = troubleWith(text)
                if (trouble != Trouble.Foreign) scanning = false
                when (trouble) {
                    null -> connect(text)
                    // Other codes lie about as well: the camera goes on looking.
                    Trouble.Foreign -> {}
                    else -> stage = Stage.Failed(trouble)
                }
                trouble != Trouble.Foreign
            },
            onClose = { scanning = false },
        )
        return
    }
    val scan = { ask.launch(Manifest.permission.CAMERA) }
    val again = { stage = Stage.Start }
    BackHandler(enabled = stage !is Stage.Start, onBack = again)
    Page(top = { DetailBar(stringResource(R.string.add_machine), { if (stage is Stage.Start) onBack() else again() }) }) { padding ->
        when (val now = stage) {
            Stage.Start -> Form(padding) {
                if (hasCamera) ScanCard(scan)
                SettingsGroup(stringResource(R.string.without_code)) {
                    row {
                        SettingsRow(
                            stringResource(R.string.paste_link),
                            icon = R.drawable.ic_clipboard_paste,
                            second = stringResource(R.string.paste_link_hint),
                            onClick = ::paste,
                        ) {}
                    }
                    row {
                        SettingsRow(
                            stringResource(R.string.over_ssh),
                            icon = R.drawable.ic_key_round,
                            second = stringResource(R.string.over_ssh_hint),
                            onClick = onSsh,
                        )
                    }
                }
            }

            is Stage.Offered -> Told(R.drawable.ic_link, stringResource(R.string.link_title), stringResource(R.string.link_body), Modifier.padding(padding)) {
                PillButton(stringResource(R.string.ssh_connect), { connect(now.link) }, Modifier.fillMaxWidth(), kind = ButtonKind.Primary)
                PillButton(stringResource(R.string.not_now), onBack, Modifier.fillMaxWidth())
            }

            Stage.Connecting -> Row(
                Modifier.fillMaxSize().padding(padding),
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x8, Alignment.CenterHorizontally),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Spinner()
                Text(stringResource(R.string.machine_connecting), style = Theme.type.step, color = Theme.colors.secondary)
            }

            is Stage.Failed -> Told(
                now.trouble.icon,
                stringResource(now.trouble.title),
                now.reason ?: stringResource(now.trouble.body),
                Modifier.padding(padding),
            ) {
                val link = now.link
                when (now.trouble) {
                    Trouble.NoCamera ->
                        PillButton(stringResource(R.string.open_settings), context::openAppSettings, Modifier.fillMaxWidth(), kind = ButtonKind.Primary)
                    Trouble.TooOld -> InstallLine()
                    Trouble.PhoneTooOld ->
                        PillButton(stringResource(R.string.new_version), { links.openUri(newVersions.page) }, Modifier.fillMaxWidth(), kind = ButtonKind.Primary)
                    else -> {}
                }
                val kind = if (now.trouble == Trouble.PhoneTooOld) ButtonKind.Default else ButtonKind.Primary
                when {
                    now.trouble == Trouble.NoCamera -> {}
                    link != null -> PillButton(stringResource(R.string.try_again), { connect(link) }, Modifier.fillMaxWidth(), kind = kind)
                    hasCamera -> PillButton(stringResource(R.string.scan_again), scan, Modifier.fillMaxWidth(), kind = kind, icon = R.drawable.ic_camera)
                    else -> PillButton(stringResource(R.string.try_again), again, Modifier.fillMaxWidth(), kind = kind)
                }
                if (now.trouble == Trouble.NoCamera || now.trouble == Trouble.Foreign) {
                    PillButton(stringResource(R.string.paste_link), ::paste, Modifier.fillMaxWidth(), icon = R.drawable.ic_clipboard_paste)
                }
            }
        }
    }
}

/**
 * Runs what it is given once the user was asked for the permissions a machine
 * needs, so that the first attempt already has access to the local network.
 */
@Composable
fun rememberPermitted(): (() -> Unit) -> Unit {
    val context = LocalContext.current
    var pending by remember { mutableStateOf<(() -> Unit)?>(null) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        pending?.invoke()
        pending = null
    }
    return { then ->
        val permissions = context.permissionsToRequestOnPairing()
        if (permissions.isEmpty()) {
            then()
        } else if (pending == null) {
            // Asked again meanwhile, Android would answer at once, before the user does.
            pending = then
            ask.launch(permissions)
        }
    }
}

@Composable
private fun ScanCard(onScan: () -> Unit) {
    CardOf {
        Column(
            Modifier.padding(start = Theme.space.x20, end = Theme.space.x20, top = Theme.space.x32, bottom = Theme.space.x20),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x14),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Badge(R.drawable.ic_qr_code, large = true)
            Titled(stringResource(R.string.scan_title), together(stringResource(R.string.scan_where), PAIR_COMMAND))
            PillButton(stringResource(R.string.scan), onScan, Modifier.fillMaxWidth(), kind = ButtonKind.Primary, icon = R.drawable.ic_camera)
        }
    }
}

/** What a page or a card is about, in the middle of it, and a sentence under it. */
@Composable
fun Titled(title: String, body: String?, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x4), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(title, Modifier.semantics { heading() }, style = Theme.type.pageTitle, textAlign = TextAlign.Center)
        if (body != null) Text(body, style = Theme.type.step.copy(lineBreak = LineBreak.Heading), color = Theme.colors.secondary, textAlign = TextAlign.Center)
    }
}

/** An icon in a tile, over what a page or a sheet is about. */
@Composable
fun Badge(@DrawableRes icon: Int, large: Boolean = false, tint: Color = Theme.colors.ink) {
    Box(
        Modifier.size(if (large) Theme.size.brand else Theme.size.badge).clip(PanelShape).background(Theme.colors.fill),
        contentAlignment = Alignment.Center,
    ) {
        Icon(painterResource(icon), null, Modifier.size(if (large) Theme.size.badgeIconLarge else Theme.size.badgeIcon), tint = tint)
    }
}

/** A page that has one thing to say, and what can be done about it. */
@Composable
private fun Told(@DrawableRes icon: Int, title: String, body: String, modifier: Modifier = Modifier, buttons: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x24),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x16, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Badge(icon, large = true)
        Titled(title, body, Modifier.padding(horizontal = Theme.space.x12))
        Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8), content = buttons)
    }
}

/**
 * The camera over the whole screen, and a frame to hold the code in. [onCode]
 * hears of every code and answers whether it was one of Miniphant's.
 */
@Composable
private fun Finder(onCode: (String) -> Boolean, onClose: () -> Unit) {
    var foreign by remember { mutableStateOf(false) }
    // The camera's picture is dark or colourful whatever the theme: what is written on it is white.
    val window = LocalActivity.current?.window
    DisposableEffect(window) {
        val bars = window?.let { WindowCompat.getInsetsController(it, it.decorView) }
        val before = bars?.isAppearanceLightStatusBars
        bars?.isAppearanceLightStatusBars = false
        onDispose { if (before != null) bars.isAppearanceLightStatusBars = before }
    }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        QrScanner(onCode = { foreign = !onCode(it) }, Modifier.fillMaxSize())
        Box(Modifier.align(Alignment.Center).size(Theme.size.finder).border(Theme.size.finderLine, Color.White, PanelShape))
        Box(Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = Theme.space.x16)) {
            Box(Modifier.padding(top = Theme.space.x6).clip(Round).background(Color.Black.copy(alpha = SHADE))) {
                IconAction(R.drawable.ic_x, stringResource(R.string.close), onClose, tint = Color.White)
            }
            Text(
                stringResource(R.string.finder_title),
                Modifier.align(Alignment.TopCenter).padding(top = Theme.space.x18).semantics { heading() },
                style = Theme.type.barTitle,
                color = Color.White,
            )
            Text(
                together(stringResource(if (foreign) R.string.finder_foreign else R.string.finder_hint), PAIR_COMMAND),
                Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = Theme.space.x24)
                    .clip(PanelShape)
                    .background(Color.Black.copy(alpha = SHADE))
                    .padding(horizontal = Theme.space.x16, vertical = Theme.space.x8)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                style = Theme.type.step,
                color = Color.White,
                textAlign = TextAlign.Center,
            )
        }
    }
}

private const val PAIR_COMMAND = "mphd pair"

/** [text] with [words] in it never on two lines. */
private fun together(text: String, words: String): String = text.replace(words, words.replace(' ', '\u00A0'))

/** How dark the ground of what is written over the camera's picture is, so that it can be read on a white wall. */
private const val SHADE = 0.5f

/** The machine [id] was added: it, and the machines it brought along. The user meant [other], if that is not null. */
@Composable
fun ConnectedScreen(hubs: HubRepository, machines: List<MachineState>, id: String, other: String?, onAnywhere: () -> Unit, onDone: () -> Unit) {
    val machine = machines.find { it.id == id }
    if (machine == null) {
        LaunchedEffect(Unit) { onDone() }
        return
    }
    val along by hubs.cameAlong.collectAsStateWithLifecycle()
    val came = along[id].orEmpty()
    LaunchedEffect(along) { hubs.told(id) }
    val yours by hubs.yours.state.collectAsStateWithLifecycle()
    // What came before has nothing to do with this machine: Home tells of it.
    val before = rememberSaveable { yours.news.filterIsInstance<News.Added>().map { it.about } }
    val added = yours.news.filterIsInstance<News.Added>().filter { it.about !in before }
    // Listed here they are told of, and stay as long as the page does.
    var shown by rememberSaveable { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(added) {
        shown = (shown + added.map { it.about }).distinct()
        hubs.yours.told(added)
    }
    Page(top = {}) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            Column(
                Modifier
                    .weight(1f)
                    .verticalScroll(rememberScrollState())
                    .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.size.topBar, bottom = Theme.space.x12),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x14),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Spacer(Modifier.size(Theme.space.x4))
                Badge(R.drawable.ic_check, large = true, tint = Theme.colors.added)
                Titled(
                    stringResource(R.string.connected_to, machine.name),
                    if (shown.isNotEmpty() || came.any { it.id != null }) stringResource(R.string.came_along, machine.name) else null,
                    Modifier.padding(bottom = Theme.space.x6),
                )
                machines.find { it.id == other }?.let { FormText(stringResource(R.string.connected_other, it.name)) }
                SettingsGroup(label = null) {
                    row { Added(machine) }
                    for (one in machines) {
                        if (one.hub in shown && one.id != id) row { Added(one) }
                    }
                    for (brought in came) {
                        val added = machines.find { it.id == brought.id }
                        if (added != null) {
                            row { Added(added) }
                        } else if (brought.id == null) {
                            row {
                                SettingsRow(
                                    brought.name,
                                    icon = R.drawable.ic_laptop,
                                    second = stringResource(if (brought.coming) R.string.machine_connecting else R.string.came_not),
                                ) { if (brought.coming) Spinner() else EndIcon(R.drawable.ic_wifi_off) }
                            }
                        }
                    }
                }
                if (machine.ssh == null && !machine.demo && !machine.anywhere) {
                    SettingsGroup(label = null) {
                        row {
                            SettingsRow(
                                stringResource(R.string.anywhere_works_home),
                                icon = R.drawable.ic_globe,
                                second = stringResource(R.string.anywhere_works_home_hint),
                                onClick = onAnywhere,
                            )
                        }
                    }
                }
            }
            BottomButton(stringResource(R.string.show_sessions), onClick = onDone)
        }
    }
}

@Composable
private fun Added(machine: MachineState) {
    val sessions = machine.sessions.size
    SettingsRow(
        machine.name,
        icon = machine.icon,
        second = if (machine.connected) pluralStringResource(R.plurals.sessions_count, sessions, sessions) else machine.state(LocalResources.current),
    ) {
        if (machine.connected) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.added)
    }
}

/** The button a page ends with, always in reach. */
@Composable
fun BottomButton(text: String, enabled: Boolean = true, onClick: () -> Unit) {
    if (rememberCrowded()) return
    PillButton(
        text,
        onClick,
        Modifier
            .fillMaxWidth()
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
        // Without anything to do it does not call for attention.
        kind = if (enabled) ButtonKind.Primary else ButtonKind.Default,
        enabled = enabled,
    )
}
