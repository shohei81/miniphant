package dev.miniphant.app.ui

import android.content.res.Resources
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.Nearness
import dev.miniphant.app.R
import dev.miniphant.app.ago
import dev.miniphant.app.name
import dev.miniphant.app.nearness
import dev.miniphant.app.oldness
import dev.miniphant.app.readBy
import dev.miniphant.app.says
import dev.miniphant.app.share
import dev.miniphant.app.startsOver
import dev.miniphant.app.tokens
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Quota
import uniffi.mphant_ffi.QuotaWindow
import uniffi.mphant_ffi.Spent
import uniffi.mphant_ffi.UsageOverview
import uniffi.mphant_ffi.usageOverview

private const val ASK_EVERY_MS = 60_000L

/** What is left of each account's limits and what is paid by key, on all machines together, [at] a time in seconds since the Unix epoch. */
class UsageNow(val overview: UsageOverview, val at: Long)

/** The usage as the machines told it last, asked again each minute while the app is in front. */
@Composable
fun rememberUsage(hubs: HubRepository, machines: List<MachineState>): UsageNow {
    val answers by hubs.usage.collectAsStateWithLifecycle()
    var minute by remember { mutableLongStateOf(System.currentTimeMillis() / 1000) }
    val connected = machines.filter { it.connected }.map { it.id }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(connected) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                minute = System.currentTimeMillis() / 1000
                // Each by itself: the first count of a long history takes a while.
                for (id in connected) launch { hubs.askUsage(id) }
                delay(ASK_EVERY_MS)
            }
        }
    }
    return remember(answers, minute) {
        // The minute began before what came since.
        val now = answers.maxOfOrNull { it.receivedAt.toLong() }?.coerceAtLeast(minute) ?: minute
        UsageNow(usageOverview(answers, now.toULong()), now)
    }
}

/** The cards of the usage, under a heading of their own; none while there is nothing to say. */
fun LazyListScope.usageCards(usage: UsageNow, resources: Resources, japanese: Boolean, nameOf: (String) -> String?) {
    val quotas = usage.overview.quotas.filter { quota -> quota.windows.isNotEmpty() || quota.extra.any { it.says(resources) != null } }
    val spent = usage.overview.spent.filter { it.says(resources, japanese) != null }
    if (quotas.isEmpty() && spent.isEmpty()) return
    item(key = "usage") { SectionHeader(stringResource(R.string.usage)) }
    items(quotas, key = { "quota/${it.id}" }) { QuotaCard(it, usage.at, nameOf) }
    items(spent, key = { "spent/${it.provider}" }) { SpentCard(it, nameOf) }
}

/** An account's limits: each window with what is left of it, the money beside them, and who read that where. */
@Composable
private fun QuotaCard(quota: Quota, now: Long, nameOf: (String) -> String?) {
    val resources = LocalResources.current
    val old = oldness(quota.asOf, now)
    UsageCard(quota.mark, quota.name, quota.plan, listOfNotNull(quota.account, old?.let(resources::ago)).joinToString(" · "), pale = old != null) {
        for (window in quota.windows) Window(window, now)
        for (extra in quota.extra) {
            val text = extra.says(resources) ?: continue
            Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x6)) {
                Text(text, style = Theme.type.second)
                extra.share?.let { LeftBar(it) }
            }
        }
        quota.readBy(resources, now, nameOf)?.let { Text(it, style = Theme.type.label, color = Theme.colors.secondary) }
    }
}

/** What was paid by key at a provider, as the agents counted it. */
@Composable
private fun SpentCard(spent: Spent, nameOf: (String) -> String?) {
    val resources = LocalResources.current
    val japanese = isJapanese()
    val sums = spent.says(resources, japanese) ?: return
    UsageCard(spent.mark, spent.name, plan = null, second = "") {
        Text(sums, style = Theme.type.second)
        val unpriced = spent.month.unpriced
        val notes = listOfNotNull(
            if (spent.month.cost != null) stringResource(R.string.usage_estimate) else null,
            if (spent.month.cost != null && unpriced > 0uL) stringResource(R.string.usage_unpriced, resources.tokens(unpriced, japanese)) else null,
            spent.seen.says(resources, nameOf).ifEmpty { null },
        )
        for (note in notes) Text(note, style = Theme.type.label, color = Theme.colors.secondary)
    }
}

@Composable
private fun UsageCard(mark: String, name: String, plan: String?, second: String, pale: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    CardOf {
        Column(
            Modifier.padding(Theme.space.x16).alpha(if (pale) Theme.OLD else 1f),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            Row(
                Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AgentMark(mark, size = Theme.size.rowIcon, tint = Theme.colors.ink)
                Column(Modifier.weight(1f)) {
                    Text(name, style = Theme.type.strong)
                    if (second.isNotEmpty()) Text(second, style = Theme.type.label, color = Theme.colors.secondary)
                }
                if (plan != null) Text(plan, style = Theme.type.second, color = Theme.colors.secondary)
            }
            content()
        }
    }
}

/** A window of a quota. A screen reader says it in one: its name, what is left, and when it starts over. */
@Composable
private fun Window(window: QuotaWindow, now: Long) {
    val resources = LocalResources.current
    val left = window.leftPercent.toInt()
    Column(Modifier.semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(Theme.space.x6)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
            Text(window.name(resources), Modifier.weight(1f), style = Theme.type.second)
            Text(stringResource(R.string.usage_left, left), style = Theme.type.second)
        }
        LeftBar(left / 100f)
        window.resetsAt?.let { Text(resources.startsOver(it, now), style = Theme.type.label, color = Theme.colors.secondary) }
    }
}

/** How much is left, from 0 to 1. */
@Composable
private fun LeftBar(left: Float) {
    val color = when (nearness((left * 100).roundToInt())) {
        Nearness.Far -> Theme.colors.secondary
        Nearness.Near -> Theme.colors.attention
        Nearness.Over -> Theme.colors.danger
    }
    Box(Modifier.fillMaxWidth().height(Theme.size.bar).clip(Round).background(Theme.colors.fillPressed)) {
        Box(Modifier.fillMaxWidth(left).fillMaxHeight().clip(Round).background(color))
    }
}
