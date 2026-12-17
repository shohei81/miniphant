package dev.miniphant.app.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.pairingLinkAddress

/** A pairing link that parsed, and the hub address inside it. */
private class Candidate(val link: String, val address: String)

private fun candidate(text: String): Candidate? {
    val link = text.trim()
    return try {
        Candidate(link, pairingLinkAddress(link))
    } catch (_: HubException) {
        null
    }
}

/**
 * Takes a pairing link from the camera or the keyboard, shows which hub it
 * leads to, and hands it to [onPair] once the user agrees.
 *
 * The link is a credential, so none of this state is saved with the
 * activity: after a rotation it has to be entered again.
 */
@Composable
fun PairingScreen(
    machines: List<MachineState>,
    replaces: MachineState?,
    onPair: (link: String, name: String?) -> Unit,
    onBack: () -> Unit,
) {
    var candidate by remember { mutableStateOf<Candidate?>(null) }
    var scanning by rememberSaveable { mutableStateOf(false) }

    val stepBack = {
        when {
            candidate != null -> candidate = null
            scanning -> scanning = false
            else -> onBack()
        }
    }
    BackHandler(onBack = stepBack)

    Page(top = { DetailBar(stringResource(R.string.pairing_title), stepBack) }, keyboard = true) { padding ->
        val found = candidate
        when {
            found != null -> Confirm(
                address = found.address,
                replaces = replaces ?: machines.find { it.address == found.address },
                onPair = { name -> onPair(found.link, name) },
                onCancel = stepBack,
                padding,
            )

            scanning -> Scan(
                onFound = {
                    scanning = false
                    candidate = it
                },
                Modifier.fillMaxSize().padding(padding),
            )

            else -> Enter(onFound = { candidate = it }, onScan = { scanning = true }, padding)
        }
    }
}

@Composable
private fun Enter(onFound: (Candidate) -> Unit, onScan: () -> Unit, padding: PaddingValues) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    // Not rememberTextFieldState, which would save the link with the activity.
    val link = remember { TextFieldState() }
    var rejected by remember { mutableStateOf<String?>(null) }
    val invalid = rejected != null && link.text.contentEquals(rejected)
    var cameraDenied by remember { mutableStateOf(false) }
    val askForCamera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) onScan() else cameraDenied = true
    }
    val camera = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

    fun submit(text: String) {
        val found = candidate(text)
        if (found != null) onFound(found) else rejected = text
    }

    Form(padding) {
        FormText(stringResource(R.string.pairing_intro))
        Well(stringResource(R.string.pairing_command))
        if (camera) {
            // Scanning is what most come here to do; without a camera, continuing with a typed link is.
            PillButton(
                stringResource(R.string.scan_qr),
                onClick = {
                    val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
                    if (granted == PackageManager.PERMISSION_GRANTED) {
                        onScan()
                    } else {
                        askForCamera.launch(Manifest.permission.CAMERA)
                    }
                },
                Modifier.fillMaxWidth(),
                kind = ButtonKind.Primary,
            )
            if (cameraDenied) FormText(stringResource(R.string.camera_denied), problem = true)
        }
        // A secure field shows dots and is typed as a password, so the link
        // neither lingers on screen nor ends up in the keyboard's suggestions.
        SecretField(
            state = link,
            label = stringResource(R.string.pairing_link),
            problem = if (invalid) stringResource(R.string.pairing_link_invalid) else null,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            PillButton(
                stringResource(R.string.paste),
                onClick = {
                    scope.launch {
                        val pasted = clipboard.getClipEntry()?.clipData?.getItemAt(0)?.text
                        if (pasted != null) submit(pasted.toString())
                    }
                },
                Modifier.weight(1f),
            )
            PillButton(
                stringResource(R.string.continue_),
                onClick = { submit(link.text.toString()) },
                Modifier.weight(1f),
                kind = if (camera) ButtonKind.Default else ButtonKind.Primary,
                enabled = link.text.isNotBlank(),
            )
        }
    }
}

@Composable
private fun Scan(onFound: (Candidate) -> Unit, modifier: Modifier = Modifier) {
    var foreign by remember { mutableStateOf(false) }
    Box(modifier) {
        QrScanner(
            onCode = { text ->
                val found = candidate(text)
                foreign = found == null
                if (found != null) onFound(found)
            },
            Modifier.fillMaxSize(),
        )
        // On the background rather than on the picture, so that it reads whatever the camera sees.
        val shape = RoundedCornerShape(Theme.radius.control)
        Text(
            stringResource(if (foreign) R.string.scan_not_pairing_code else R.string.scan_hint),
            Modifier
                .align(Alignment.BottomCenter)
                .padding(Theme.space.x24)
                .clip(shape)
                .background(Theme.colors.background)
                .border(Theme.size.line, Theme.colors.line, shape)
                .padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
            style = Theme.type.second,
            color = if (foreign) Theme.colors.danger else Theme.colors.ink,
        )
    }
}

@Composable
private fun Confirm(
    address: String,
    replaces: MachineState?,
    onPair: (name: String?) -> Unit,
    onCancel: () -> Unit,
    padding: PaddingValues,
) {
    var name by rememberSaveable { mutableStateOf("") }
    Form(padding) {
        Labelled(stringResource(R.string.hub_address)) {
            Well(address)
        }
        FormText(stringResource(R.string.pairing_confirm))
        FormText(stringResource(R.string.pairing_device))
        if (replaces != null) {
            FormText(stringResource(R.string.pairing_replaces, replaces.name))
        } else {
            Field(
                value = name,
                onValueChange = { name = it },
                label = stringResource(R.string.machine_name),
                hint = stringResource(R.string.machine_name_hint),
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            PillButton(stringResource(R.string.cancel), onCancel, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.pair),
                onClick = { onPair(name.trim().ifEmpty { null }) },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
        }
    }
}
