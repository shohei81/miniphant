package dev.miniphant.app

/**
 * What a bot asks to do in its browser, read from an approval the hub
 * titled `browser: …`: the page, the element acted on, and what was typed
 * into the form it sends, one `label: value` a line (secrets as `•••`).
 */
data class BrowserAsk(val page: String, val element: String?, val form: String?)

/**
 * The parts of a browser approval, or null for any other approval and for
 * a detail not laid out as the hub lays it out, which is then shown as it is.
 */
fun browserAsk(title: String, detail: String): BrowserAsk? {
    if (!title.startsWith("browser:")) return null
    val lines = detail.lines()
    val page = lines.firstOrNull()?.removePrefixOrNull("Page: ") ?: return null
    var element: String? = null
    val form = StringBuilder()
    var inForm = false
    for (line in lines.drop(1)) {
        when {
            inForm -> {
                // A field is indented by two; a line that is not continues
                // the value before it, typed with a line break in it.
                if (form.isNotEmpty()) form.append('\n')
                form.append(line.removePrefix("  "))
            }
            line == "Form:" -> inForm = true
            element == null && line.startsWith("Element: ") -> element = line.removePrefix("Element: ")
            else -> return null
        }
    }
    return BrowserAsk(page, element, form.toString().takeIf { inForm && it.isNotEmpty() })
}

private fun String.removePrefixOrNull(prefix: String): String? = if (startsWith(prefix)) substring(prefix.length) else null
