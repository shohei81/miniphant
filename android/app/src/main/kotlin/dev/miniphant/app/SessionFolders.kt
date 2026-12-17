package dev.miniphant.app

/** How many folders New session offers and keeps per machine. */
const val SESSION_FOLDERS = 8

/** The harnesses New session starts, in herdr's names; null is a plain shell. */
val SESSION_HARNESSES: List<String?> = listOf("claude", "codex", "opencode", "omp", "grok", null)

/**
 * The folders New session offers on a machine: those sessions were last
 * opened in from this phone, most recent first, then the folders its live
 * sessions work in, each once and at most [limit] in all.
 */
fun sessionFolders(recent: List<String>, working: List<String?>, limit: Int = SESSION_FOLDERS): List<String> =
    (recent + working.filterNotNull())
        .map(::trimmedFolder)
        .filter { it.isNotEmpty() }
        .distinct()
        .take(limit)

/** [recent] with [folder] put first, as kept after a session opens in it. */
fun rememberingFolder(folder: String, recent: List<String>, limit: Int = SESSION_FOLDERS): List<String> {
    val trimmed = trimmedFolder(folder)
    return (listOf(trimmed) + recent.filter { it != trimmed }).take(limit)
}

/** The same folder however it was written: no trailing slash but on `/`. */
private fun trimmedFolder(folder: String): String = folder.trim().let { if (it.length > 1) it.trimEnd('/').ifEmpty { "/" } else it }
