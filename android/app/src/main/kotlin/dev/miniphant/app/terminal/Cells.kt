package dev.miniphant.app.terminal

import uniffi.mphant_ffi.ScreenRun

/** How many columns of a terminal the character [codePoint] takes, given whether it is [wide]: combining ones none. */
fun cellsOf(codePoint: Int, wide: Boolean): Int = when (Character.getType(codePoint).toByte()) {
    Character.NON_SPACING_MARK, Character.ENCLOSING_MARK, Character.FORMAT -> 0
    else -> if (wide) 2 else 1
}

/**
 * Walks through the characters of [text] as a terminal places them: for each
 * with the marks that follow it, where it starts and ends in the text and
 * how many columns it takes. [wide] says which characters take two.
 */
inline fun eachCell(text: String, wide: (Int) -> Boolean, visit: (start: Int, end: Int, cells: Int) -> Unit) {
    var at = 0
    while (at < text.length) {
        val first = text.codePointAt(at)
        val start = at
        at += Character.charCount(first)
        while (at < text.length) {
            val next = text.codePointAt(at)
            if (cellsOf(next, false) != 0) break
            at += Character.charCount(next)
        }
        visit(start, at, cellsOf(first, wide(first)).coerceAtLeast(1))
    }
}

/** What stands in the columns [from] until [to] of a line, without the blanks at its end. */
fun textIn(line: List<ScreenRun>, from: Int, to: Int, wide: (Int) -> Boolean): String {
    val out = StringBuilder()
    var column = 0
    for (run in line) {
        eachCell(run.text, wide) { start, end, cells ->
            if (column in from until to) out.append(run.text, start, end)
            column += cells
        }
    }
    return out.trimEnd().toString()
}

/** The columns of the word at [column] of a line: letters, digits and what paths and addresses are made of. */
fun wordAt(line: List<ScreenRun>, column: Int, wide: (Int) -> Boolean): IntRange {
    val parts = ArrayList<Triple<Int, Int, Boolean>>()
    var at = 0
    for (run in line) {
        eachCell(run.text, wide) { start, _, cells ->
            val c = run.text.codePointAt(start)
            parts += Triple(at, at + cells - 1, Character.isLetterOrDigit(c) || (c < 128 && c.toChar() in "_-./~:@%+=#?&"))
            at += cells
        }
    }
    val hit = parts.indexOfFirst { column in it.first..it.second }
    if (hit < 0 || !parts[hit].third) return column..column
    var first = hit
    var last = hit
    while (first > 0 && parts[first - 1].third) first--
    while (last < parts.lastIndex && parts[last + 1].third) last++
    return parts[first].first..parts[last].second
}

/** What a composition that read [sent] in the terminal needs to read [text]: how many characters to take back, what to add. */
fun correction(sent: String, text: String): Pair<Int, String> {
    var common = sent.commonPrefixWith(text).length
    if (common > 0 && Character.isHighSurrogate(sent[common - 1])) common--
    return sent.codePointCount(common, sent.length) to text.substring(common)
}

/** What is left in the terminal of a word that reads [sent] there, after a backspace. */
fun shortened(sent: String): String =
    if (sent.isEmpty()) sent else sent.substring(0, sent.offsetByCodePoints(sent.length, -1))

// What follows is asked for each cell of each frame, so its answers are kept.

/** How the sign [c] is written for Android not to draw it as a coloured picture; null for what stands as it is. */
fun signOf(c: Char): String? {
    val at = c - '\u2000'
    if (at !in signs.indices) return null
    return signs[at] ?: when (c) {
        // Android has these as pictures only.
        '\u23F5' -> "\u25BA"
        '\u23F8' -> "\u2016"
        '\u23F9' -> "\u25A0"
        '\u23FA' -> "\u25CF"
        else -> "$c\uFE0E"
    }.also { signs[at] = it }
}

private val signs = arrayOfNulls<String>(0x1000)

/** The arms of a box-drawing character, each 0 (none), 1 (light), 2 (heavy) or 3 (double). */
data class Arms(val left: Int, val up: Int, val right: Int, val down: Int)

/**
 * The arms of the lines agents draw frames and tables with; null for the
 * characters left to the font. Drawn by the app, they meet from cell to cell
 * whatever the font's own glyphs measure.
 */
fun armsOf(c: Char): Arms? = arms.getOrNull(c - '\u2500')

private val arms = arrayOfNulls<Arms>(0x80).apply {
    // For each: the character, then its left, up, right and down arm.
    val table = "─1010 ━2020 │0101 ┃0202 ┌0011 ┏0022 ┐1001 ┓2002 └0110 ┗0220 ┘1100 ┛2200 ├0111 ┣0222 ┤1101 ┫2202 " +
        "┬1011 ┳2022 ┴1110 ┻2220 ┼1111 ╋2222 ═3030 ║0303 ╔0033 ╗3003 ╚0330 ╝3300 ╠0333 ╣3303 ╦3033 ╩3330 ╬3333 " +
        "╭0011 ╮1001 ╯1100 ╰0110 ╴1000 ╵0100 ╶0010 ╷0001 ╸2000 ╹0200 ╺0020 ╻0002 ╼1020 ╾2010 ╽0102 ╿0201 " +
        "┠0212 ┨1202 ┯2021 ┷2120 ┝0121 ┥2101 ┿2121 ╂1212 ┰1012 ┸1210 ╌1010 ╎0101 ┄1010 ┆0101 ┈1010 ┊0101 ╞0131 ╡3101 ╪3131 ╫1313"
    for (entry in table.split(' ')) {
        val (left, up, right, down) = entry.drop(1).map { it.digitToInt() }
        set(entry[0] - '\u2500', Arms(left, up, right, down))
    }
}

/** The part of its cell a block element fills, as fractions from the top left; null for any other character. */
fun blockOf(c: Char): FloatArray? = blocks.getOrNull(c - '\u2580')

private val blocks = Array(0x20) { filledBy('\u2580' + it) }

private fun filledBy(c: Char): FloatArray? = when (c) {
    '█' -> floatArrayOf(0f, 0f, 1f, 1f)
    '▀' -> floatArrayOf(0f, 0f, 1f, 0.5f)
    '▔' -> floatArrayOf(0f, 0f, 1f, 0.125f)
    '▐' -> floatArrayOf(0.5f, 0f, 1f, 1f)
    '▕' -> floatArrayOf(0.875f, 0f, 1f, 1f)
    in '▁'..'▇' -> floatArrayOf(0f, 1f - (c - '▁' + 1) / 8f, 1f, 1f)
    in '▉'..'▏' -> floatArrayOf(0f, 0f, (7 - (c - '▉')) / 8f, 1f)
    '▖' -> floatArrayOf(0f, 0.5f, 0.5f, 1f)
    '▗' -> floatArrayOf(0.5f, 0.5f, 1f, 1f)
    '▘' -> floatArrayOf(0f, 0f, 0.5f, 0.5f)
    '▝' -> floatArrayOf(0.5f, 0f, 1f, 0.5f)
    else -> null
}
