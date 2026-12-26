package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import dev.miniphant.app.Asks
import dev.miniphant.app.R
import dev.miniphant.app.grouped
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.AskAnswer
import uniffi.mphant_ffi.DeviceKind
import uniffi.mphant_ffi.HubException

/** How long a card is on screen before it takes a yes. */
private const val SETTLE_MILLIS = 500L

/**
 * Another machine wants to be let in to [machine], over whatever is open: who
 * says it asks, the number its screen shows too if it is the one, and what the
 * user can say. Put away unanswered with [onDismiss], it goes on waiting.
 */
@Composable
fun AsksSheet(asks: Asks, machine: String, answer: suspend (AskAnswer) -> Unit, onDismiss: () -> Unit) {
    // Here already, so that the time below begins when the card shows.
    if (LocalLocked.current) return
    val scope = rememberCoroutineScope()
    var busy by remember(asks) { mutableStateOf(false) }
    var problem by remember(asks) { mutableStateOf<String?>(null) }
    val other = asks.wants.name
    // A tap meant for what was here before the card, or for the request before this one, lets nobody in.
    var settled by remember(asks) { mutableStateOf(false) }
    LaunchedEffect(asks) {
        delay(SETTLE_MILLIS)
        settled = true
    }
    fun say(what: AskAnswer) {
        if (!settled && what != AskAnswer.REFUSE) return
        busy = true
        problem = null
        scope.launch {
            // Taken, the hub says that nobody asks any more, and the sheet goes.
            try {
                answer(what)
            } catch (e: HubException) {
                problem = e.message
                busy = false
            }
        }
    }
    LowerSheet(onDismiss) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x8, bottom = Theme.space.x12)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Badge(
                when (asks.wants.kind) {
                    DeviceKind.PHONE -> R.drawable.ic_smartphone
                    DeviceKind.TABLET -> R.drawable.ic_tablet
                    DeviceKind.COMPUTER -> R.drawable.ic_monitor
                },
            )
            Titled(stringResource(R.string.asks_title, other), stringResource(R.string.asks_where, machine))
            Text(
                grouped(asks.wants.number),
                // Read out digit by digit, as it is to be compared.
                Modifier.semantics { contentDescription = asks.wants.number.toList().joinToString(" ") },
                style = Theme.type.digits,
                maxLines = 1,
                softWrap = false,
            )
            Text(stringResource(R.string.asks_number), style = Theme.type.step, color = Theme.colors.secondary, textAlign = TextAlign.Center)
            problem?.let { Text(it, style = Theme.type.label, color = Theme.colors.danger, textAlign = TextAlign.Center) }
            Column(Modifier.padding(top = Theme.space.x4), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                PillButton(stringResource(R.string.asks_allow), { say(AskAnswer.ALLOW) }, Modifier.fillMaxWidth(), kind = ButtonKind.Primary, enabled = !busy)
                if (asks.wants.both) {
                    PillButton(stringResource(R.string.asks_both), { say(AskAnswer.ALLOW_BOTH) }, Modifier.fillMaxWidth(), enabled = !busy)
                }
                PillButton(stringResource(R.string.asks_refuse), { say(AskAnswer.REFUSE) }, Modifier.fillMaxWidth(), kind = ButtonKind.Danger, enabled = !busy)
            }
            Text(
                if (asks.wants.both) {
                    stringResource(R.string.asks_means_both, other, machine, machine, other)
                } else {
                    stringResource(R.string.asks_means, other, machine)
                },
                style = Theme.type.label.copy(lineBreak = LineBreak.Heading),
                color = Theme.colors.secondary,
                textAlign = TextAlign.Center,
            )
        }
    }
}
