package dev.miniphant.app

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import android.os.SystemClock
import androidx.core.content.edit
import uniffi.mphant_ffi.Status

private const val DAY_MILLIS = 24 * 60 * 60 * 1000L

/** A reconnect that takes less is none. */
private const val BRIEF_MILLIS = 5_000L

/** How many are kept for a machine, the latest. */
private const val KEPT = 50

/** A time [machine] was not connected; [to] is null while it lasts. [why] is what ended the app before, if that was it. */
data class Outage(val machine: String, val from: Long, val to: Long?, val why: String?)

/** When and why this app was not running before it started. */
data class Ended(val at: Long, val why: String)

/** When the machines were not connected in the last day, also while the app did not run: for whoever is to find out why a question came late. */
class Outages(private val stored: SharedPreferences, private var ended: Ended?, private val clock: () -> Long = System::currentTimeMillis) {
    private var kept = stored.getString(KEY, null).orEmpty().lines().mapNotNull(::read)

    @Synchronized
    fun machinesChanged(machines: List<MachineState>) {
        val now = clock()
        val before = kept
        // The connection is often lost a moment before the app ends.
        ended?.let { end -> kept = kept.map { if (it.to == null && it.why == null && it.from <= end.at) it.copy(why = end.why) else it } }
        for (machine in machines) {
            val open = kept.find { it.machine == machine.id && it.to == null }
            if (machine.active && machine.status !is Status.Connected) {
                if (open == null) kept = kept + Outage(machine.id, ended?.at ?: now, null, ended?.why)
            } else if (open != null) {
                kept = kept - open
                if (now - open.from >= BRIEF_MILLIS) kept = kept + open.copy(to = now)
            }
        }
        // Only the machines there are as the app starts were away since it ended.
        if (machines.isNotEmpty()) ended = null
        val there = machines.map { it.id }.toSet()
        kept = kept.filter { it.machine in there && (it.to == null || it.to > now - DAY_MILLIS) }
            .groupBy { it.machine }.values.flatMap { it.takeLast(KEPT) }
        if (kept != before) stored.edit { putString(KEY, kept.joinToString("\n") { "${it.machine}|${it.from}|${it.to ?: ""}|${it.why ?: ""}" }) }
    }

    /** Those of [machine], the latest first. */
    @Synchronized
    fun of(machine: String): List<Outage> = kept.filter { it.machine == machine }.sortedByDescending { it.from }

    private fun read(line: String): Outage? {
        val (machine, from, to, why) = line.split('|').takeIf { it.size == 4 } ?: return null
        return Outage(machine, from.toLongOrNull() ?: return null, to.toLongOrNull(), why.ifEmpty { null })
    }

    private companion object {
        const val KEY = "outages"
    }
}

/** What Android knows of the end of this app's last process; before Android 11 it tells nothing. */
fun Context.lastEnd(): Ended? {
    val booted = System.currentTimeMillis() - SystemClock.elapsedRealtime()
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
    val last = getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(null, 0, 1).firstOrNull()
    if (last == null || last.timestamp < booted) return Ended(booted, "PHONE_RESTARTED")
    val reason = when (last.reason) {
        ApplicationExitInfo.REASON_ANR -> "ANR"
        ApplicationExitInfo.REASON_CRASH, ApplicationExitInfo.REASON_CRASH_NATIVE -> "CRASH"
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "EXCESSIVE_RESOURCE_USAGE"
        ApplicationExitInfo.REASON_LOW_MEMORY -> "LOW_MEMORY"
        ApplicationExitInfo.REASON_SIGNALED -> "SIGNALED"
        ApplicationExitInfo.REASON_USER_REQUESTED -> "USER_REQUESTED"
        ApplicationExitInfo.REASON_USER_STOPPED -> "USER_STOPPED"
        else -> "REASON_${last.reason}"
    }
    // Android's own words: on some phones they name what of the maker's did it.
    return Ended(last.timestamp, listOfNotNull(reason, last.description?.replace(Regex("[|\\s]+"), " ")).joinToString(" "))
}
