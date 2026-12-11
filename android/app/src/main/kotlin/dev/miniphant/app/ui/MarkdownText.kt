package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import dev.miniphant.app.Markdown
import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Markdown.Inline

/**
 * Shows Markdown as plain text on the background, in [style]. Nothing in it
 * is coloured: headings are heavier, code is monospace on a fill, a link is
 * underlined. Links open in the browser.
 */
@Composable
fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Theme.type.body,
    highlight: Highlight? = null,
) {
    val blocks = remember(text) { Markdown.parse(text) }
    Blocks(blocks, style, modifier, highlight)
}

/** How many matches of [query] [MarkdownText] shows for [text]: what it shows, not how it is written. */
fun markdownMatches(text: String, query: String): Int = matches(Markdown.parse(text), query)

private fun matches(blocks: List<Block>, query: String): Int = blocks.sumOf { matches(it, query) }

private fun matches(block: Block, query: String): Int =
    when (block) {
        is Block.Paragraph -> occurrences(Markdown.plain(block.text), query).size
        is Block.Heading -> occurrences(Markdown.plain(block.text), query).size
        is Block.Code -> occurrences(block.text, query).size
        is Block.Items -> block.items.sumOf { matches(it, query) }
        is Block.Quote -> matches(block.blocks, query)
        Block.Rule -> 0
    }

/** [highlight] counts its current match from the start of [blocks]. */
@Composable
private fun Blocks(blocks: List<Block>, style: TextStyle, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    val code = Theme.colors.fill
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        var skipped = 0
        for (block in blocks) {
            val here = highlight?.after(skipped)
            if (highlight != null) skipped += matches(block, highlight.query)
            when (block) {
                is Block.Paragraph -> Text(highlighted(styled(block.text, code), here), style = style)

                is Block.Heading -> Text(
                    highlighted(styled(block.text, code), here),
                    style = if (block.level == 1) Theme.type.barTitle else style.copy(fontWeight = FontWeight.SemiBold),
                )

                // Inside the answer's own selection already.
                is Block.Code -> Well(block.text, selectable = false, highlight = here)

                is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
                    var inItems = 0
                    for ((index, item) in block.items.withIndex()) {
                        val itemHighlight = here?.after(inItems)
                        if (here != null) inItems += matches(item, here.query)
                        Row {
                            Text(
                                block.first?.let { "${it + index}." } ?: "•",
                                Modifier.widthIn(min = Theme.space.x20).padding(end = Theme.space.x4),
                                style = style,
                            )
                            Blocks(item, style, highlight = itemHighlight)
                        }
                    }
                }

                is Block.Quote -> {
                    val bar = Theme.colors.line
                    val width = Theme.size.quoteBar
                    Blocks(
                        block.blocks,
                        style,
                        Modifier
                            .drawBehind {
                                val stroke = width.toPx()
                                drawLine(bar, Offset(stroke / 2, 0f), Offset(stroke / 2, size.height), stroke)
                            }
                            .padding(start = Theme.space.x12),
                        highlight = here,
                    )
                }

                Block.Rule -> Line()
            }
        }
    }
}

private fun styled(inlines: List<Inline>, code: Color): AnnotatedString =
    buildAnnotatedString { append(inlines, code) }

private fun AnnotatedString.Builder.append(inlines: List<Inline>, code: Color) {
    for (inline in inlines) {
        when (inline) {
            is Inline.Text -> append(inline.text)

            is Inline.Code -> withStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = code)) {
                append(inline.text)
            }

            is Inline.Strong -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(inline.children, code) }

            is Inline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(inline.children, code) }

            is Inline.Strike -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) {
                append(inline.children, code)
            }

            is Inline.Link -> {
                val link = TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline))
                withLink(LinkAnnotation.Url(inline.url, link)) { append(inline.children, code) }
            }

            Inline.Break -> append('\n')
        }
    }
}
