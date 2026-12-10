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
fun MarkdownText(text: String, modifier: Modifier = Modifier, style: TextStyle = Theme.type.body) {
    val blocks = remember(text) { Markdown.parse(text) }
    Blocks(blocks, style, modifier)
}

@Composable
private fun Blocks(blocks: List<Block>, style: TextStyle, modifier: Modifier = Modifier) {
    val code = Theme.colors.fill
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        for (block in blocks) {
            when (block) {
                is Block.Paragraph -> Text(styled(block.text, code), style = style)

                is Block.Heading -> Text(
                    styled(block.text, code),
                    style = if (block.level == 1) Theme.type.barTitle else style.copy(fontWeight = FontWeight.SemiBold),
                )

                // Inside the answer's own selection already.
                is Block.Code -> Well(block.text, selectable = false)

                is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
                    for ((index, item) in block.items.withIndex()) {
                        Row {
                            Text(
                                block.first?.let { "${it + index}." } ?: "•",
                                Modifier.widthIn(min = Theme.space.x20).padding(end = Theme.space.x4),
                                style = style,
                            )
                            Blocks(item, style)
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
