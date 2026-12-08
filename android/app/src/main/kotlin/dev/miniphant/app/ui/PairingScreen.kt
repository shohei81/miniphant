package dev.miniphant.app.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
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
@OptIn(ExperimentalMaterial3Api::class)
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

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.pairing_title)) },
                navigationIcon = {
                    IconButton(onClick = stepBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), stringResource(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        val found = candidate
        when {
            found != null -> Confirm(
                address = found.address,
                replaces = replaces ?: machines.find { it.address == found.address },
                onPair = { name -> onPair(found.link, name) },
                onCancel = stepBack,
                modifier,
            )

            scanning -> Scan(
                onFound = {
                    scanning = false
                    candidate = it
                },
                modifier,
            )

            else -> Enter(onFound = { candidate = it }, onScan = { scanning = true }, modifier)
        }
    }
}

@Composable
private fun Enter(onFound: (Candidate) -> Unit, onScan: () -> Unit, modifier: Modifier = Modifier) {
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

    fun submit(text: String) {
        val found = candidate(text)
        if (found != null) onFound(found) else rejected = text
    }

    Column(
        modifier.verticalScroll(rememberScrollState()).imePadding().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(stringResource(R.string.pairing_intro), style = MaterialTheme.typography.bodyLarge)
        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.small) {
            SelectionContainer {
                Text(
                    stringResource(R.string.pairing_command),
                    Modifier.fillMaxWidth().padding(12.dp),
                    fontFamily = FontFamily.Monospace,
                )
            }
        }
        if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
            Button(
                onClick = {
                    val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
                    if (granted == PackageManager.PERMISSION_GRANTED) {
                        onScan()
                    } else {
                        askForCamera.launch(Manifest.permission.CAMERA)
                    }
                },
                Modifier.fillMaxWidth(),
            ) {
                Text(stringResource(R.string.scan_qr))
            }
            if (cameraDenied) {
                Text(
                    stringResource(R.string.camera_denied),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }
        // A secure field shows dots and is typed as a password, so the link
        // neither lingers on screen nor ends up in the keyboard's suggestions.
        OutlinedSecureTextField(
            state = link,
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.pairing_link)) },
            supportingText = if (invalid) {
                { Text(stringResource(R.string.error_invalid_link)) }
            } else {
                null
            },
            isError = invalid,
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            TextButton(
                onClick = {
                    scope.launch {
                        val pasted = clipboard.getClipEntry()?.clipData?.getItemAt(0)?.text
                        if (pasted != null) submit(pasted.toString())
                    }
                },
            ) {
                Text(stringResource(R.string.paste))
            }
            Button(onClick = { submit(link.text.toString()) }, enabled = link.text.isNotBlank()) {
                Text(stringResource(R.string.continue_))
            }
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
        Surface(
            Modifier.align(Alignment.BottomCenter).padding(24.dp),
            shape = MaterialTheme.shapes.medium,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) {
            Text(
                stringResource(if (foreign) R.string.scan_not_pairing_code else R.string.scan_hint),
                Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
private fun Confirm(
    address: String,
    replaces: MachineState?,
    onPair: (name: String?) -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var name by rememberSaveable { mutableStateOf("") }
    Column(
        modifier.verticalScroll(rememberScrollState()).imePadding().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column {
            Text(
                stringResource(R.string.hub_address),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(address, style = MaterialTheme.typography.headlineSmall, fontFamily = FontFamily.Monospace)
        }
        Text(stringResource(R.string.pairing_confirm), style = MaterialTheme.typography.bodyMedium)
        if (replaces != null) {
            Text(stringResource(R.string.pairing_replaces, replaces.name), style = MaterialTheme.typography.bodyMedium)
        } else {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.machine_name)) },
                supportingText = { Text(stringResource(R.string.machine_name_hint)) },
                singleLine = true,
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            OutlinedButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) }
            Button(onClick = { onPair(name.trim().ifEmpty { null }) }) { Text(stringResource(R.string.pair)) }
        }
    }
}
