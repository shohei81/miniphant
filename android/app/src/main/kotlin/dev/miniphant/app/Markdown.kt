package dev.miniphant.app

import uniffi.mphant_ffi.MarkdownPiece

/**
 * The Markdown an agent writes, as a tree: paragraphs, headings, lists,
 * quotes, code blocks, pictures and formulas, and inside them emphasis,
 * code, links and formulas.
 *
 * Deliberately not all of CommonMark. A reply is parsed again every time it
 * grows by a few words, so whatever is unfinished (an open code fence, a
 * `**` without its partner) must still read well: it is shown as far as it
 * goes instead of being rejected. Pipe tables, SVG and images are recognized;
 * other inline HTML stays as written. Where the formulas are is the client
 * core's to say.
 */
object Markdown {
    sealed interface Block {
        data class Paragraph(val text: List<Inline>) : Block

        data class Heading(val level: Int, val text: List<Inline>) : Block

        data class Code(val text: String, val language: String? = null) : Block

        /** A pipe table: [headers] are the header cells, [rows] the body rows of cells. */
        data class Table(
            val headers: List<List<Inline>>,
            val rows: List<List<List<Inline>>>,
        ) : Block

        /** An SVG, from a ```svg fence or a raw `<svg>` block. */
        data class Svg(val source: String) : Block

        /** An image from `![alt](url)` or `<img src="..." alt="...">`; [url] may be a path of the session's. */
        data class Image(val alt: String, val url: String) : Block

        /** A formula on a line of its own. */
        data class Formula(val latex: String) : Block

        /**
         * [first] is the number of the first item of an ordered list, null for bullets. [done] has the items with a
         * box, by their place, and whether it is ticked.
         */
        data class Items(
            val first: Int?,
            val items: List<List<Block>>,
            val done: Map<Int, Boolean> = emptyMap(),
        ) : Block

        data class Quote(val blocks: List<Block>) : Block

        data object Rule : Block
    }

    sealed interface Inline {
        data class Text(val text: String) : Inline

        data class Code(val text: String) : Inline

        data class Strong(val children: List<Inline>) : Inline

        data class Emphasis(val children: List<Inline>) : Inline

        data class Strike(val children: List<Inline>) : Inline

        data class Link(val children: List<Inline>, val url: String) : Inline

        /** A formula; one to [display] on its own only where a line of its own cannot be, as in a table. */
        data class Formula(val latex: String, val display: Boolean) : Inline

        /** An image among words, which a paragraph is split at. */
        data class Image(val alt: String, val url: String) : Inline

        /** A line break the author asked for. */
        data object Break : Inline
    }

    /** Text without formulas, or with them as they are written. */
    fun parse(text: String): List<Block> = Reader(emptyList()).blocks(lines(text))

    /** Text with its formulas told apart, as `markdownPieces` does. */
    fun parse(pieces: List<MarkdownPiece>): List<Block> {
        val formulas = ArrayList<MarkdownPiece.Math>()
        // A formula goes through the reading as one mark, whatever is in it.
        val text = pieces.joinToString("") {
            when (it) {
                is MarkdownPiece.Text -> it.text
                is MarkdownPiece.Math -> {
                    formulas += it
                    "$MARK_START${formulas.lastIndex}$MARK_END"
                }
            }
        }
        return Reader(formulas).blocks(lines(text))
    }

    private fun lines(text: String): List<String> = text.replace("\r\n", "\n").split('\n')

    /** Characters for private use around the number of a formula. */
    private const val MARK_START = '\uE000'
    private const val MARK_END = '\uE001'

    private val fence = Regex("""^ {0,3}(```+|~~~+)(.*)$""")
    private val heading = Regex("""^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$""")
    private val rule = Regex("""^ {0,3}([-*_])( *\1){2,} *$""")
    private val quote = Regex("""^ {0,3}> ?(.*)$""")
    private val item = Regex("""^( {0,3})([-*+]|\d{1,9}[.)])( +|$)(.*)$""")
    private val box = Regex("""^\[([ xX])] +(?=\S)""")
    private val url = Regex("""https?://[^\s<>]*[^\s<>.,;:!?)\]'"]""")
    private val imgTag = Regex("""(?is)<img\b[^>]*>""")
    private val imgSrc = Regex("""(?i)src\s*=\s*["']([^"']*)["']""")
    private val imgAlt = Regex("""(?i)alt\s*=\s*["']([^"']*)["']""")
    private val svgLine = Regex("""(?is)^\s*<svg\b.*""")
    private val tableRule = Regex("""^ {0,3}\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)+\|?\s*$""")

    private class Reader(private val formulas: List<MarkdownPiece.Math>) {
        fun blocks(lines: List<String>): List<Block> {
            val blocks = ArrayList<Block>()
            var at = 0
            while (at < lines.size) {
                val line = lines[at]
                val fenced = fence.find(line)
                val listed = item.find(line)
                when {
                    line.isBlank() -> at++

                    fenced != null -> {
                        val marker = fenced.groupValues[1]
                        val language = fenced.groupValues[2].trim().substringBefore(' ').substringBefore('{').trim().ifEmpty { null }
                        // Runs to the end when the agent has not closed it yet.
                        val end = (at + 1 until lines.size).firstOrNull { closes(lines[it], marker) } ?: lines.size
                        val body = lines.subList(at + 1, end).joinToString("\n")
                        blocks += if (language.equals("svg", ignoreCase = true)) Block.Svg(body) else Block.Code(body, language)
                        at = end + 1
                    }

                    svgLine.matches(line) -> {
                        val end = (at until lines.size).firstOrNull { lines[it].contains("</svg>", ignoreCase = true) }
                            ?: (lines.size - 1)
                        blocks += Block.Svg(lines.subList(at, end + 1).joinToString("\n"))
                        at = end + 1
                    }

                    imgTag.containsMatchIn(line) && line.trimStart().startsWith("<img", ignoreCase = true) -> {
                        val tag = imgTag.find(line)!!.value
                        val src = imgSrc.find(tag)?.groupValues?.get(1).orEmpty()
                        val alt = imgAlt.find(tag)?.groupValues?.get(1).orEmpty()
                        if (src.isNotEmpty()) blocks += Block.Image(alt, src) else blocks += paragraph(inline(line))
                        at++
                    }

                    at + 1 < lines.size && line.contains('|') && tableRule.matches(lines[at + 1]) -> {
                        val headers = cells(line).map { inline(it) }
                        val rows = ArrayList<List<List<Inline>>>()
                        var next = at + 2
                        while (next < lines.size && lines[next].isNotBlank() && lines[next].contains('|')) {
                            rows += cells(lines[next]).map { inline(it) }
                            next++
                        }
                        blocks += Block.Table(headers, rows)
                        at = next
                    }

                    rule.matches(line) -> {
                        blocks += Block.Rule
                        at++
                    }

                    heading.matches(line) -> {
                        val (marks, title) = heading.find(line)!!.destructured
                        blocks += Block.Heading(marks.length, inline(title))
                        at++
                    }

                    quote.matches(line) -> {
                        val end = (at until lines.size).firstOrNull { !quote.matches(lines[it]) } ?: lines.size
                        blocks += Block.Quote(blocks(lines.subList(at, end).map { quote.find(it)!!.groupValues[1] }))
                        at = end
                    }

                    listed != null -> {
                        val ordered = listed.groupValues[2].first().isDigit()
                        val items = ArrayList<List<Block>>()
                        val done = HashMap<Int, Boolean>()
                        while (at < lines.size) {
                            val start = item.find(lines[at])
                            if (start == null || start.groupValues[2].first().isDigit() != ordered) break
                            // Whatever is indented past the marker belongs to the item.
                            val indent = start.groupValues[1].length + start.groupValues[2].length + 1
                            val tick = box.find(start.groupValues[4])
                            if (tick != null) done[items.size] = tick.groupValues[1] != " "
                            val body = arrayListOf(start.groupValues[4].substring(tick?.value?.length ?: 0))
                            at++
                            while (at < lines.size) {
                                val next = lines[at]
                                val continues = when {
                                    // A blank line stays in the item if what follows is still indented.
                                    next.isBlank() -> lines.getOrNull(at + 1).orEmpty().let {
                                        it.isNotBlank() && it.indentation() >= indent
                                    }
                                    next.indentation() >= indent -> true
                                    // A paragraph may go on without its indentation.
                                    else -> body.last().isNotBlank() && !startsBlock(next)
                                }
                                if (!continues) break
                                body += if (next.indentation() >= indent) next.substring(indent) else next.trimStart()
                                at++
                            }
                            items += blocks(body)
                            while (at < lines.size && lines[at].isBlank()) at++
                        }
                        val first = if (ordered) listed.groupValues[2].dropLast(1).toInt() else null
                        blocks += Block.Items(first, items, done)
                    }

                    else -> {
                        val end = (at + 1 until lines.size).firstOrNull {
                            lines[it].isBlank() || startsBlock(lines[it]) || startsTable(lines, it)
                        } ?: lines.size
                        blocks += paragraph(inline(lines.subList(at, end).joinToString("\n") { it.trimStart() }))
                        at = end
                    }
                }
            }
            return blocks
        }

        /** Whether [line] ends the code block that [marker] opened. */
        private fun closes(line: String, marker: String): Boolean =
            line.trim().let { it.startsWith(marker) && it.all { c -> c == marker[0] } }

        private fun String.indentation(): Int = indexOfFirst { it != ' ' }.let { if (it < 0) length else it }

        private fun startsBlock(line: String): Boolean =
            fence.matches(line) || heading.matches(line) || rule.matches(line) || quote.matches(line) ||
                item.matches(line) || svgLine.matches(line) ||
                line.trimStart().startsWith("<img", ignoreCase = true)

        /** True when a pipe table starts at [at]: a row with at least one pipe, then its rule. */
        private fun startsTable(lines: List<String>, at: Int): Boolean =
            at + 1 < lines.size && lines[at].contains('|') && tableRule.matches(lines[at + 1])

        /** The cells of one row of a pipe table: outer pipes are optional. */
        private fun cells(line: String): List<String> =
            line.trim().removePrefix("|").removeSuffix("|").split('|').map { it.trim() }

        /** Parses the inside of a paragraph, heading or link text. */
        private fun inline(text: String): List<Inline> {
            val out = ArrayList<Inline>()
            val plain = StringBuilder()
            fun flush() {
                if (plain.isNotEmpty()) out += Inline.Text(plain.toString())
                plain.clear()
            }

            var at = 0
            while (at < text.length) {
                val c = text[at]
                val wordBefore = at > 0 && text[at - 1].isLetterOrDigit()
                when {
                    c == '\\' && at + 1 < text.length && text[at + 1] == '\n' -> {
                        flush()
                        out += Inline.Break
                        at += 2
                    }

                    c == '\\' && at + 1 < text.length && !text[at + 1].isLetterOrDigit() -> {
                        plain.append(text[at + 1])
                        at += 2
                    }

                    c == '\n' -> {
                        // Two spaces before the end of a line ask for a break;
                        // otherwise lines of one paragraph flow together.
                        if (plain.endsWith("  ")) {
                            while (plain.endsWith(' ')) plain.setLength(plain.length - 1)
                            flush()
                            out += Inline.Break
                        } else {
                            plain.append(' ')
                        }
                        at++
                    }

                    c == MARK_START -> {
                        val end = text.indexOf(MARK_END, at)
                        val formula = if (end < 0) null else text.substring(at + 1, end).toIntOrNull()?.let(formulas::getOrNull)
                        if (formula == null) {
                            plain.append(c)
                            at++
                        } else {
                            flush()
                            out += Inline.Formula(formula.latex, formula.display)
                            at = end + 1
                        }
                    }

                    c == '!' && text.getOrNull(at + 1) == '[' -> {
                        val image = image(text, at)
                        if (image == null) {
                            plain.append(c)
                            at++
                        } else {
                            flush()
                            out += image.first
                            at = image.second
                        }
                    }

                    c == '`' -> {
                        val ticks = text.substring(at).takeWhile { it == '`' }
                        val close = text.indexOf(ticks, at + ticks.length)
                        if (close < 0) {
                            plain.append(ticks)
                            at += ticks.length
                        } else {
                            flush()
                            out += Inline.Code(text.substring(at + ticks.length, close).replace('\n', ' ').trim())
                            at = close + ticks.length
                        }
                    }

                    c == '[' -> {
                        val link = link(text, at)
                        if (link == null) {
                            plain.append(c)
                            at++
                        } else {
                            flush()
                            out += link.first
                            at = link.second
                        }
                    }

                    c == '<' && url.matchesAt(text, at + 1) -> {
                        val address = url.matchAt(text, at + 1)!!.value
                        if (text.getOrNull(at + 1 + address.length) == '>') {
                            flush()
                            out += Inline.Link(listOf(Inline.Text(address)), address)
                            at += address.length + 2
                        } else {
                            plain.append(c)
                            at++
                        }
                    }

                    c == 'h' && !wordBefore && url.matchesAt(text, at) -> {
                        // One of the machine itself ends where Japanese goes on without a space.
                        val address = addressAt(text, at) ?: url.matchAt(text, at)!!.value
                        flush()
                        out += Inline.Link(listOf(Inline.Text(address)), address)
                        at += address.length
                    }

                    // An underscore inside a word is part of the word: snake_case.
                    (c == '*' || c == '~' || (c == '_' && !wordBefore)) -> {
                        val span = span(text, at)
                        if (span == null) {
                            plain.append(c)
                            at++
                        } else {
                            flush()
                            out += span.first
                            at = span.second
                        }
                    }

                    else -> {
                        plain.append(c)
                        at++
                    }
                }
            }
            flush()
            return out
        }

        /** The emphasis that opens at [at] and the index after it, if it is closed. */
        private fun span(text: String, at: Int): Pair<Inline, Int>? {
            val mark = text[at]
            val double = text.getOrNull(at + 1) == mark
            if (mark == '~' && !double) return null
            val marker = if (double) "$mark$mark" else "$mark"
            val start = at + marker.length
            if (start >= text.length || text[start].isWhitespace()) return null
            var close = text.indexOf(marker, start)
            // A single mark must not stop at the first half of a double one.
            while (!double && close >= 0 && (text.getOrNull(close + 1) == mark || text[close - 1] == mark)) {
                close = text.indexOf(marker, close + 2)
            }
            // In `**a *b***` the first of the three marks closes the inner emphasis.
            if (double && close >= 0 && text.getOrNull(close + 2) == mark) close++
            if (close <= start || text[close - 1].isWhitespace()) return null
            if (mark == '_' && text.getOrNull(close + marker.length)?.isLetterOrDigit() == true) return null
            val children = inline(text.substring(start, close))
            val inline = when {
                mark == '~' -> Inline.Strike(children)
                double -> Inline.Strong(children)
                else -> Inline.Emphasis(children)
            }
            return inline to close + marker.length
        }

        /** An address that is no path: `file.rs:12` is one. */
        private val scheme = Regex("^[A-Za-z][A-Za-z0-9+.-]*:(?!\\d)")

        /** The `[text](address)` that opens at [at], or its text alone where it leads to a file, and the index after it. */
        private fun link(text: String, at: Int): Pair<List<Inline>, Int>? {
            val (label, address, end) = target(text, at) ?: return null
            if (isPage(address)) return listOf(Inline.Link(inline(label), address)) to end
            if (address.isNotEmpty() && scheme.find(address) == null) return inline(label) to end
            // Nothing but ordinary web and mail links is made tappable.
            if (!address.startsWith("https://") && !address.startsWith("http://") && !address.startsWith("mailto:")) {
                return null
            }
            return listOf(Inline.Link(inline(label), address)) to end
        }

        /** The `![alt](address)` that opens at [at] and the index after it. */
        private fun image(text: String, at: Int): Pair<Inline, Int>? {
            val (alt, address, end) = target(text, at + 1) ?: return null
            return if (address.isEmpty()) null else Inline.Image(alt, address) to end
        }

        /** What is in the brackets and the parentheses that open at [at], and the index after them. */
        private fun target(text: String, at: Int): Triple<String, String, Int>? {
            val close = text.indexOf("](", at)
            if (close < 0 || text.indexOf('\n', at).let { it in 0 until close }) return null
            var depth = 0
            var end = -1
            for (i in close + 2 until text.length) {
                when (text[i]) {
                    '(' -> depth++
                    ')' -> if (depth == 0) end = i else depth--
                }
                if (end >= 0) break
            }
            if (end < 0) return null
            val inside = text.substring(close + 2, end).trim()
            // An address may be followed by a title in quotes; only the address matters. One with blanks stands in `<>`.
            val address = if (inside.startsWith('<') && '>' in inside) inside.substring(1, inside.indexOf('>')) else inside.substringBefore(' ')
            return Triple(text.substring(at + 1, close), address, end + 1)
        }

        /** A paragraph, split at the pictures and formulas in it that take lines of their own. */
        private fun paragraph(text: List<Inline>): List<Block> {
            val out = ArrayList<Block>()
            var words = ArrayList<Inline>()
            fun flush() {
                if (words.any { it != Inline.Break && (it as? Inline.Text)?.text?.isBlank() != true }) {
                    out += Block.Paragraph(trimmed(words))
                }
                words = ArrayList()
            }
            for (inline in text) {
                when {
                    inline is Inline.Image -> {
                        flush()
                        out += Block.Image(inline.alt, inline.url)
                    }
                    inline is Inline.Formula && inline.display -> {
                        flush()
                        out += Block.Formula(inline.latex)
                    }
                    else -> words += inline
                }
            }
            flush()
            return out
        }

        /** Without the blanks a split leaves at either end. */
        private fun trimmed(words: List<Inline>): List<Inline> {
            val out = words.dropWhile { it == Inline.Break }.dropLastWhile { it == Inline.Break }.toMutableList()
            (out.first() as? Inline.Text)?.let { out[0] = Inline.Text(it.text.trimStart()) }
            (out.last() as? Inline.Text)?.let { out[out.lastIndex] = Inline.Text(it.text.trimEnd()) }
            return out
        }
    }

    /** What [inlines] show, as one string: what a paragraph or heading reads. */
    fun plain(inlines: List<Inline>): String =
        inlines.joinToString("") {
            when (it) {
                is Inline.Text -> it.text
                is Inline.Code -> it.text
                is Inline.Strong -> plain(it.children)
                is Inline.Emphasis -> plain(it.children)
                is Inline.Strike -> plain(it.children)
                is Inline.Link -> plain(it.children)
                is Inline.Formula -> it.latex
                is Inline.Image -> it.alt
                Inline.Break -> "\n"
            }
        }
}
