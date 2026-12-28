package dev.miniphant.app

import uniffi.mphant_ffi.KnownFolder

/** Where what the machine found stands among the ranks of the folders known before. */
private const val FOUND = 2

/** [path] as people write it: below [home] with `~`. */
fun shortPath(path: String, home: String): String = when {
    home.isEmpty() -> path
    path == home -> "~"
    path.startsWith("$home/") -> "~" + path.removePrefix(home)
    else -> path
}

/** [path] in full, where it is written below [home] with `~`. */
fun longPath(path: String, home: String): String = if (path == "~" || path.startsWith("~/")) home + path.drop(1) else path

/** The path typed into a folder search, if it is one: it starts with `/` or `~`. */
fun typedPath(query: String): String? {
    val typed = query.trim()
    if (typed != "~" && !typed.startsWith("/") && !typed.startsWith("~/")) return null
    return if (typed.length > 1) typed.trimEnd('/').ifEmpty { "/" } else typed
}

/**
 * The folders whose path has the letters of [query] in order, the best
 * first: with the query in the folder's own name, then with it anywhere in
 * the path, then the rest, each as [folders] has them. What the machine
 * [found] itself comes after those with it in the name. All without a query.
 */
fun foldersFor(query: String, folders: List<KnownFolder>, found: List<KnownFolder> = emptyList()): List<KnownFolder> {
    val wanted = query.filterNot { it.isWhitespace() }
    if (wanted.isEmpty()) return folders
    val known = folders.mapTo(HashSet()) { it.path }
    val ranked = folders
        .mapNotNull { folder ->
            val rank = when {
                folderName(folder.path).startsWith(wanted, ignoreCase = true) -> 0
                folderName(folder.path).contains(wanted, ignoreCase = true) -> 1
                folder.path.contains(wanted, ignoreCase = true) -> 3
                hasInOrder(folder.path, wanted) -> 4
                else -> return@mapNotNull null
            }
            rank to folder
        }
    return (ranked + found.filter { it.path !in known }.map { FOUND to it })
        .sortedBy { it.first }
        .map { it.second }
}

internal fun hasInOrder(text: String, letters: String): Boolean {
    var at = 0
    for (letter in letters) {
        at = text.indexOf(letter, at, ignoreCase = true) + 1
        if (at == 0) return false
    }
    return true
}

/** Whether the machine said that [path], absolute, is in a repository: a session there can have a working tree of its own. */
fun inRepo(path: String, folders: List<KnownFolder>): Boolean = folders.any { it.repo && it.path == path }

/** The folder [path] is in; null for the top. */
fun parentFolder(path: String): String? = when {
    path == "/" -> null
    else -> path.substringBeforeLast('/').ifEmpty { "/" }
}
