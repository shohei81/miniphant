package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.describe
import dev.miniphant.app.describeStatus
import dev.miniphant.app.kind
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

private const val SCREEN_LINES = 200u
private const val REFRESH_MILLIS = 1000L

/**
 * A key herdr understands and the cap its button shows. Key caps are not
 * translated; [spoken] names the ones a screen reader cannot read out.
 */
private class QuickKey(val key: String, val cap: String, @param:StringRes val spoken: Int? = null)

private val quickKeys = listOf(
    QuickKey("enter", "Enter"),
    QuickKey("esc", "Esc"),
    QuickKey("tab", "Tab"),
    QuickKey("up", "↑", R.string.key_up),
    QuickKey("down", "↓", R.string.key_down),
    QuickKey("1", "1"),
    QuickKey("2", "2"),
    QuickKey("3", "3"),
    QuickKey("y", "y"),
    QuickKey("n", "n"),
)

/** One session: its terminal, a prompt field, and the keys that answer an agent's questions. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionScreen(
    hubs: HubRepository,
    machine: MachineState?,
    key: SessionKey,
    onBack: () -> Unit,
) {
    if (machine == null) {
        // The machine was removed, e.g. before a notification about it was tapped.
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val resources = LocalResources.current
    val current = machine.sessions.find { it.id == key.sessionId }
    // Keeps the title in place after the session ends.
    val lastSeen = remember { Ref<Session>() }
    if (current != null) lastSeen.value = current
    val known = lastSeen.value

    var screen by remember { mutableStateOf("") }
    var readError by remember { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, current != null) {
        if (current == null) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    screen = hubs.read(key, SCREEN_LINES).trimEnd()
                    readError = null
                } catch (e: HubException) {
                    readError = e.describe(resources)
                }
                delay(REFRESH_MILLIS)
            }
        }
    }

    val connected = machine.status is Status.Connected
    val notice = when {
        !connected -> machine.describeStatus(resources)
        current == null && machine.snapshot != null -> stringResource(R.string.session_ended)
        else -> readError
    }
    val usable = connected && current != null

    val scope = rememberCoroutineScope()
    val snackbars = remember { SnackbarHostState() }
    var prompt by rememberSaveable { mutableStateOf("") }

    /** Runs a command and shows why it failed, if it did: the hub refuses with a reason worth reading. */
    fun send(command: suspend () -> Unit) {
        scope.launch {
            try {
                command()
            } catch (e: HubException) {
                snackbars.currentSnackbarData?.dismiss()
                snackbars.showSnackbar(e.describe(resources))
            }
        }
    }

    Scaffold(
        // On the scaffold rather than its content, so that the snackbar
        // carrying a refusal also stays above the keyboard.
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            known?.let { StatusDot(it.kind) }
                            Text(known?.agent ?: machine.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        Text(
                            listOfNotNull(
                                known?.let { stringResource(it.kind.label) },
                                known?.title,
                                known?.workspace,
                                machine.name.takeIf { known != null },
                            ).joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), stringResource(R.string.back))
                    }
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbars) },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            Terminal(screen, Modifier.weight(1f))
            if (notice != null) {
                Text(
                    notice,
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            Row(
                Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (quick in quickKeys) {
                    val spoken = quick.spoken?.let { stringResource(it) }
                    AssistChip(
                        onClick = { send { hubs.keys(key, listOf(quick.key)) } },
                        label = {
                            Text(
                                quick.cap,
                                if (spoken != null) Modifier.semantics { contentDescription = spoken } else Modifier,
                            )
                        },
                        enabled = usable,
                    )
                }
            }
            OutlinedTextField(
                value = prompt,
                onValueChange = { prompt = it },
                modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
                enabled = usable,
                placeholder = { Text(stringResource(R.string.prompt_hint)) },
                trailingIcon = {
                    IconButton(
                        onClick = {
                            val text = prompt
                            send {
                                hubs.prompt(key, text)
                                // Only a delivered prompt leaves the field; a refused one stays to be sent again.
                                if (prompt == text) prompt = ""
                            }
                        },
                        enabled = usable && prompt.isNotBlank(),
                    ) {
                        Icon(painterResource(R.drawable.ic_send), stringResource(R.string.send))
                    }
                },
                maxLines = 4,
            )
        }
    }
}

@Composable
private fun Terminal(text: String, modifier: Modifier = Modifier) {
    val vertical = rememberScrollState()
    // New output is followed only from the bottom, so reading further up is
    // not interrupted once a second.
    var followed by remember { mutableIntStateOf(0) }
    LaunchedEffect(vertical.maxValue) {
        if (vertical.value >= followed) vertical.scrollTo(vertical.maxValue)
        followed = vertical.maxValue
    }
    SelectionContainer(modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerLowest)) {
        Text(
            text,
            Modifier
                .fillMaxSize()
                .verticalScroll(vertical)
                .horizontalScroll(rememberScrollState())
                .padding(12.dp),
            fontFamily = FontFamily.Monospace,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            softWrap = false,
        )
    }
}
