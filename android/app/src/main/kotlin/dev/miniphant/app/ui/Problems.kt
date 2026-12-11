package dev.miniphant.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.ProblemFix

/** How long the hub may take to report a bot busy after it was asked to have it answer again. */
private const val BUSY_WAIT_MILLIS = 3_000L

/**
 * A problem message of [bot]'s conversation: the hub's sentence, and beneath
 * it what the hub says helps.
 *
 * Trying again is offered when the hub says the same message can work as it
 * is, and once more after the problem was [fixed]: a key stored, another
 * engine chosen. The fix is the one the sentence names. Signing in and
 * installing happen on the machine, so they have no button. A problem that
 * ended a voice call ended no message, so there is nothing to try again,
 * and what answers there is the voice model: [onVoice] leads to it, as
 * [onChangeEngine] leads to the bot's engine. Only a problem that is still
 * [open], with no answer after it, offers anything but its details.
 */
@Composable
fun BotProblem(
    hubs: HubRepository,
    machine: MachineState,
    bot: BotKey,
    message: ChatMessage,
    commands: Commands,
    onChangeEngine: () -> Unit,
    onVoice: () -> Unit,
    modifier: Modifier = Modifier,
    style: TextStyle = Theme.type.body,
    open: Boolean = true,
    fixed: Boolean = false,
    busy: Boolean = false,
    onKeyStored: () -> Unit = {},
    highlight: Highlight? = null,
) {
    // An older hub sends the words only: there is nothing to offer and no detail to ask for.
    val problem = message.problem
    val secret = problem?.secret
    var addingKey by rememberSaveable { mutableStateOf(false) }
    var showingDetails by rememberSaveable { mutableStateOf(false) }

    // From the tap until the turn it started is over.
    var retrying by remember { mutableStateOf(false) }
    val busyNow by rememberUpdatedState(busy)
    LaunchedEffect(retrying) {
        if (retrying) {
            withTimeoutOrNull(BUSY_WAIT_MILLIS) { snapshotFlow { busyNow }.first { it } }
            snapshotFlow { busyNow }.first { !it }
            retrying = false
        }
    }

    val offers = problem != null && open
    val retry = offers && !problem.voice && (problem.retry || fixed)
    val fix = problem?.fix.takeIf { offers && !fixed }
    ProblemMessage(
        message.text,
        modifier,
        style = style,
        enabled = machine.controllable && !busy && !commands.busy,
        waiting = retrying,
        onRetry = if (retry) {
            {
                commands.send {
                    hubs.retry(bot, message.seq)
                    retrying = true
                }
            }
        } else {
            null
        },
        fix = when {
            fix == ProblemFix.ADD_KEY && secret != null -> stringResource(R.string.add_key)
            fix == ProblemFix.CHANGE_ENGINE && problem?.voice == true -> stringResource(R.string.change_voice)
            fix == ProblemFix.CHANGE_ENGINE -> stringResource(R.string.change_engine)
            else -> null
        },
        onFix = {
            when {
                fix == ProblemFix.ADD_KEY -> addingKey = true
                problem?.voice == true -> onVoice()
                else -> onChangeEngine()
            }
        },
        onDetails = if (problem != null) {
            { showingDetails = true }
        } else {
            null
        },
        highlight = highlight,
    )

    if (addingKey && secret != null) {
        KeySheet(
            hubs,
            machine,
            secret,
            about = message.text,
            onStored = {
                addingKey = false
                onKeyStored()
            },
            onDismiss = { addingKey = false },
        )
    }
    if (showingDetails) DetailsSheet(hubs, bot, message.seq, onDismiss = { showingDetails = false })
}

/**
 * Asks for the key a problem says is missing or was refused, and puts it
 * into the machine's vault under the name the hub gave. The key is typed as
 * a password, kept nowhere on this phone, and never shown or said again.
 */
@Composable
private fun KeySheet(
    hubs: HubRepository,
    machine: MachineState,
    secret: String,
    about: String,
    onStored: () -> Unit,
    onDismiss: () -> Unit,
) {
    // Not saved with the activity: a key belongs in the vault and nowhere else.
    val key = remember { TextFieldState() }
    var refusal by remember { mutableStateOf<String?>(null) }
    var storing by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    Sheet(
        title = stringResource(R.string.add_key),
        onDismiss = onDismiss,
        text = about,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.save),
                onClick = {
                    scope.launch {
                        storing = true
                        try {
                            hubs.setSecret(machine.id, secret, key.text.toString().trim())
                            key.clearText()
                            onStored()
                        } catch (e: HubException) {
                            // The hub's own words; it never repeats what it was sent.
                            refusal = e.message.orEmpty()
                        } finally {
                            storing = false
                        }
                    }
                },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
                enabled = machine.controllable && !storing && key.text.isNotBlank(),
            )
        },
    ) {
        SecretField(
            state = key,
            label = stringResource(R.string.bot_api_key),
            hint = stringResource(R.string.bot_api_key_hint, machine.name),
            problem = refusal,
        )
    }
}

/** The error as the hub saw it, with keys and tokens already removed there. Asked for, never shown by default. */
@Composable
private fun DetailsSheet(hubs: HubRepository, bot: BotKey, problem: ULong, onDismiss: () -> Unit) {
    var detail by remember { mutableStateOf<String?>(null) }
    var refusal by remember { mutableStateOf<String?>(null) }
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(bot, problem) {
        try {
            detail = hubs.problemDetail(bot, problem)
        } catch (e: HubException) {
            refusal = e.message.orEmpty()
        }
    }
    val context = LocalContext.current
    val label = stringResource(R.string.details)
    val known = detail
    Sheet(
        title = label,
        onDismiss = onDismiss,
        buttons = {
            PillButton(
                stringResource(if (copied) R.string.copied else R.string.copy),
                onClick = {
                    context.getSystemService(ClipboardManager::class.java)
                        .setPrimaryClip(ClipData.newPlainText(label, known))
                    copied = true
                },
                Modifier.weight(1f),
                enabled = !known.isNullOrEmpty(),
            )
            PillButton(stringResource(R.string.close), onDismiss, Modifier.weight(1f))
        },
    ) {
        val failed = refusal
        when {
            failed != null -> Text(failed, style = Theme.type.second, color = Theme.colors.danger)
            known == null -> Loading(stringResource(R.string.details_loading), rail = Theme.size.none)
            known.isEmpty() -> Text(
                stringResource(R.string.details_none),
                style = Theme.type.second,
                color = Theme.colors.secondary,
            )
            else -> Well(known, maxHeight = Theme.size.wellMax, wraps = true)
        }
    }
}
