package dev.miniphant.app

import java.text.Normalizer
import java.util.Locale

/**
 * The name a bot titled [title] gets on the hub, as the hub allows bot names:
 * 1 to 32 of `a-z`, `0-9` and `-`, not starting with `-`. Letters lose their
 * accents and case; every run of anything else becomes one `-`. Null when
 * nothing of [title] is allowed, e.g. a title in Japanese: the hub then names
 * the bot after its role.
 */
fun botName(title: String): String? {
    val folded = Normalizer.normalize(title, Normalizer.Form.NFD)
        .replace(Regex("\\p{Mn}+"), "")
        .lowercase(Locale.ROOT)
    val name = StringBuilder()
    for (c in folded) {
        if (c in 'a'..'z' || c in '0'..'9') {
            name.append(c)
        } else if (name.isNotEmpty() && name.last() != '-') {
            name.append('-')
        }
    }
    return name.toString().take(32).trimEnd('-').ifEmpty { null }
}

/**
 * The name the hub keeps for a bot this phone asked to be called [sent], read
 * from the hub's bot list: [sent] when [after] has it, else the one name in
 * [after] that was not [before], else [sent]. The hub keeps names as sent;
 * reading the list keeps what is said about the bot, such as the hub's
 * warning, on the bot the hub made.
 */
fun madeBotName(sent: String, before: Collection<String>, after: Collection<String>): String {
    if (sent in after) return sent
    return after.filter { it !in before }.singleOrNull() ?: sent
}

/**
 * What the hub warned about bots, by bot, that still stands once machine
 * [machineId] lists its bots, named [listed]: a warning stays while its bot
 * is listed, so a removed bot takes its warning with it and a bot made again
 * under the same name never shows the old one. Another machine's list says
 * nothing about its bots.
 */
fun standingWarnings(
    warnings: Map<BotKey, String>,
    machineId: String,
    listed: Collection<String>,
): Map<BotKey, String> = warnings.filterKeys { it.machineId != machineId || it.name in listed }

/** Why a new bot cannot be titled so, before the hub is asked. */
sealed interface NameProblem {
    data object Empty : NameProblem
    data class Taken(val name: String) : NameProblem
}

/** What stops a new bot titled [title] on a machine whose bots are named [taken], or null. */
fun nameProblem(title: String, taken: Collection<String>): NameProblem? {
    if (title.isBlank()) return NameProblem.Empty
    return botName(title.trim())?.takeIf { it in taken }?.let { NameProblem.Taken(it) }
}
