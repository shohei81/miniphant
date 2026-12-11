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
