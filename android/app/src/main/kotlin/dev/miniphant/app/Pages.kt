package dev.miniphant.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import java.net.URLDecoder
import uniffi.mphant_ffi.DoorProxy
import uniffi.mphant_ffi.PageLink

/*
 * Pages: what programs of a session's machine serve there on its loopback, and
 * the HTML files in the session's folder. The rules, apart from the web view.
 */

/** The version of the protocol from which on a machine leads to its pages. */
private const val LEADS = 24u

/** This phone may see the pages of the machine, now or once it is there again. */
val MachineState.showsPages: Boolean get() = !demo && !readOnly && (snapshot?.protocol ?: 0u) >= LEADS

/** It has pages for this phone as soon as it is updated. */
val MachineState.tooOldForPages: Boolean get() = snapshot.let { it != null && it.protocol < LEADS }

/** What a page shows, by the name it has at its machine. */
sealed interface PagePlace {
    /** What the agent is told. */
    val address: String

    /** The same as short as one reads it. */
    val short: String

    /** Served by a program at [url]. */
    data class Served(val url: String) : PagePlace {
        // The first page of a program has nothing behind its port.
        override val address: String get() = if (url.count { it == '/' } == 3) url.removeSuffix("/") else url
        override val short: String get() = address.removePrefix("http://")
    }

    /** An HTML file of the session's folder at [path], and what follows it in the address: `#3`. */
    data class InFile(val path: String, val rest: String = "") : PagePlace {
        override val address: String get() = path + rest
        override val short: String get() = address
    }

    /** For saved state. */
    fun encode(): String = when (this) {
        is Served -> url
        is InFile -> "$FILE$path\n$rest"
    }

    companion object {
        private const val FILE = "file\n"

        fun decode(text: String): PagePlace {
            if (!text.startsWith(FILE)) return Served(text)
            val (path, rest) = text.removePrefix(FILE).split('\n', limit = 2)
            return InFile(path, rest)
        }
    }
}

val PageLink.place: PagePlace
    get() = when (this) {
        is PageLink.Page -> PagePlace.Served(address)
        is PageLink.File -> PagePlace.InFile(path)
    }

/** An address of the machine itself, up to its path. */
private val own = Regex(
    """^(https?)://(?:localhost|[a-z0-9.-]+\.localhost|127\.\d+\.\d+\.\d+|0\.0\.0\.0|\[::1?])(?::(\d{1,5}))?(?=[/?#]|$)""",
    RegexOption.IGNORE_CASE,
)

/** The port of [url] on the machine itself; null when it leads anywhere else. */
fun ownPort(url: String): Int? {
    val (scheme, port) = own.find(url)?.destructured ?: return null
    return port.toIntOrNull() ?: if (scheme.equals("https", ignoreCase = true)) 443 else 80
}

/** Where the web view is at [url], which has the session's files at one of the ports [files]. */
fun placeOf(url: String, files: Set<Int>): PagePlace? {
    val port = ownPort(url) ?: return null
    if (port !in files) return PagePlace.Served(url)
    val path = url.substring(own.find(url)!!.value.length)
    val end = path.indexOfAny(charArrayOf('?', '#')).let { if (it < 0) path.length else it }
    val named = path.substring(0, end).trimStart('/')
    val read = try {
        URLDecoder.decode(named.replace("+", "%2B"), "UTF-8")
    } catch (_: IllegalArgumentException) {
        // A page may call itself anything.
        named
    }
    return PagePlace.InFile(read, path.substring(end))
}

/** Where something in a page leads to. */
enum class Leads { Here, Browser, Nowhere }

/**
 * Where [url] is opened that a page leads to: the machine's own pages here,
 * the web in the browser, but only when the user [touched] something. What is
 * [whole] takes the page's place; anything else is a frame in it.
 */
fun leads(url: String, whole: Boolean, touched: Boolean): Leads {
    val scheme = url.substringBefore(':').lowercase()
    return when {
        ownPort(url) != null || scheme == "about" || scheme == "blob" -> Leads.Here
        !whole -> if (scheme in setOf("http", "https", "data")) Leads.Here else Leads.Nowhere
        touched && scheme in setOf("http", "https", "mailto") -> Leads.Browser
        else -> Leads.Nowhere
    }
}

/** The end of an address in a text: neither a letter nor the beginning of another part of its name. */
private const val ENDS = """(?![A-Za-z0-9_@-]|[.:][A-Za-z0-9])"""
private val addressInText = Regex(
    """(?<![A-Za-z0-9_.:/@-])(https?://)?(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?])(:[0-9]{1,5})?$ENDS(?:[/?#][!#-;=?-Z\[\]_a-z~]*)?""",
    RegexOption.IGNORE_CASE,
)
private val fileInText = Regex(
    """(?<![A-Za-z0-9_./~%+:@-])(?:file://)?[A-Za-z0-9_./~%+@-]*[A-Za-z0-9_-]\.x?html?(?![A-Za-z0-9_/-]|[.:][A-Za-z0-9])""",
    RegexOption.IGNORE_CASE,
)

/** Where [text] names an address of the machine itself, and with [files] an HTML file. */
fun pagesIn(text: String, files: Boolean): List<IntRange> {
    val named = if (files && text.contains("htm", ignoreCase = true)) {
        fileInText.findAll(text).map { it.range }.toList()
    } else {
        emptyList()
    }
    // An address may end in the name of a file, too.
    val served = addressesIn(text)
    return (served + named.filter { file -> served.none { file.first in it } }).sortedBy { it.first }
}

private fun addressesIn(text: String): List<IntRange> {
    if (listOf("localhost", "127.0.0.1", "0.0.0.0", "[::").none { text.contains(it, ignoreCase = true) }) return emptyList()
    return addressInText.findAll(text).mapNotNull(::whole).toList()
}

/** The address of the machine itself that [text] has at [at]. */
fun addressAt(text: String, at: Int): String? = addressInText.matchAt(text, at)?.let(::whole)?.let(text::substring)

private val htmlFile = Regex("""\.x?html?$""", RegexOption.IGNORE_CASE)

/** Whether [text] is an address of the machine itself or the path of an HTML file, and nothing else. */
fun isPage(text: String): Boolean {
    val path = text.substringBefore('#').substringBefore('?')
    if (path.isEmpty() || path.any(Char::isWhitespace)) return false
    if (htmlFile.containsMatchIn(path) && ("://" !in path || path.startsWith("file://"))) return true
    return addressesIn(text).singleOrNull() == text.indices
}

/** Without what ends the sentence around it. A name alone, without a port, is none. */
private fun whole(found: MatchResult): IntRange? {
    if (found.groupValues[1].isEmpty() && found.groupValues[2].isEmpty()) return null
    var text = found.value
    while (true) {
        val last = text.last()
        val ends = last in ".,;:!?'*" || (last == ')' && text.count { it == ')' } > text.count { it == '(' })
        if (!ends) return found.range.first until found.range.first + text.length
        text = text.dropLast(1)
    }
}

/** How often a program that does not answer is tried again: soon at first, as it may be starting. */
fun retryPause(tried: Int): Long = if (tried < SOON) 2_000 else 10_000

private const val SOON = 30

/**
 * Knows when the proxy asks for its password. A page at `127.0.0.1` can ask, too,
 * and Android does not say which of the two does. The proxy asks in words that
 * are new each time and that no page knows; and before anything comes through
 * it, and only once, should one have learned them.
 */
class ProxyPass(val proxy: DoorProxy) {
    private var asked = false
    private var through = false

    /** Something is loaded: what was asked before may have been given up. */
    fun loads() {
        if (!through) asked = false
    }

    /** The proxy took the password. */
    fun through() {
        through = true
    }

    /** Whether it is the proxy that asks at [host] now, for [realm]. */
    fun asks(host: String, realm: String?): Boolean {
        if (asked || through || host != HOST || realm != proxy.realm) return false
        asked = true
        return true
    }

    companion object {
        const val HOST = "127.0.0.1"
    }
}

/** The longest side of a picture for an agent, in pixels. */
private const val PICTURE_PX = 2000

/** The size of the picture of a view of [width] by [height]: no finer than a normal screen of twice as many pixels as points. */
fun pictureSize(width: Int, height: Int, density: Float): Pair<Int, Int> {
    val scale = minOf(1f, 2 / density, PICTURE_PX.toFloat() / maxOf(width, height))
    return maxOf(1, (width * scale).toInt()) to maxOf(1, (height * scale).toInt())
}

/** The most of a page's text that is quoted. */
private const val QUOTED = 2_000

/** [draft] with what was [selected] in a page and its [address], for the user to write on. */
fun withPage(draft: String, address: String, selected: String): String {
    val quote = selected.trim().take(QUOTED)
    val said = address in draft.split(Regex("\\s+"))
    return listOfNotNull(
        draft.trimEnd().ifEmpty { null },
        quote.ifEmpty { null }?.lines()?.joinToString("\n") { "> $it" },
        address.takeUnless { said },
    ).joinToString("\n\n") + " "
}

/** How the browser of a computer calls itself that is as new as the one that says [phone]. */
fun computerAgent(phone: String): String {
    val version = Regex("""Chrome/(\d+)""").find(phone)?.groupValues?.get(1) ?: "120"
    return "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/$version.0.0.0 Safari/537.36"
}

/** Opens the page of [app] in the store, or on the web for a phone without one. */
fun Context.openStore(app: String, web: String = "https://play.google.com/store/apps/details?id=$app") {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, "market://details?id=$app".toUri()))
    } catch (_: ActivityNotFoundException) {
        startActivity(Intent(Intent.ACTION_VIEW, web.toUri()))
    }
}

/** Opens [url], which a page led to, in the app for it. */
fun Context.browse(url: String) {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, url.toUri()).addCategory(Intent.CATEGORY_BROWSABLE))
    } catch (_: ActivityNotFoundException) {
        // A phone without a mail app, say: the page stays.
    }
}
