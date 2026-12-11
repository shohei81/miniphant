package dev.miniphant.app

import uniffi.mphant_ffi.UsageWindow

/** How much of a window is left, in percent, below which its line says when it starts over. */
private const val NEARLY_GONE = 20

/** The engine's name as people know it: `claude` is Claude. */
fun usageEngineName(engine: String): String = when (engine) {
    "claude" -> "Claude"
    "codex" -> "Codex"
    else -> engine.replaceFirstChar { it.uppercase() }
}

/** A window's name: `5h`, `Week`, or the models it alone counts with its length, e.g. `Opus week`. */
fun usageWindowName(window: UsageWindow): String {
    val minutes = window.minutes.toInt()
    val length = when {
        minutes == 10_080 -> "week"
        minutes == 1_440 -> "day"
        minutes % 60 == 0 -> "${minutes / 60}h"
        else -> "${minutes}m"
    }
    val models = window.models ?: return length.replaceFirstChar { it.uppercase() }
    return "$models $length"
}

/**
 * What is left of each window, e.g. `5h 24% left · Week 72% left`. A window
 * nearly gone says when it starts over, as [time] says a Unix second.
 */
fun usageLine(windows: List<UsageWindow>, time: (Long) -> String): String = windows.joinToString(" · ") {
    val left = 100 - it.usedPercent.toInt().coerceAtMost(100)
    val text = "${usageWindowName(it)} $left% left"
    val at = it.resetsAt
    if (left <= NEARLY_GONE && at != null) "$text until ${time(at.toLong())}" else text
}
