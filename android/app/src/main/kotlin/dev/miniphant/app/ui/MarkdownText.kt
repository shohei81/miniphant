package dev.miniphant.app.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import androidx.compose.ui.unit.dp
import dev.miniphant.app.Markdown
import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Markdown.Inline

/** The colors inline Markdown needs from the theme. */
private class InlineColors(val link: Color, val codeBackground: Color)

/** Shows Markdown with the theme's own text styles. Links open in the browser. */
@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier) {
    val blocks = remember(text) { Markdown.parse(text) }
    Blocks(blocks, modifier)
}

@Composable
private fun Blocks(blocks: List<Block>, modifier: Modifier = Modifier) {
    val colors = InlineColors(MaterialTheme.colorScheme.primary, MaterialTheme.colorScheme.surfaceContainerHigh)
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (block in blocks) {
            when (block) {
                is Block.Paragraph -> Text(styled(block.text, colors), style = MaterialTheme.typography.bodyLarge)

                is Block.Heading -> Text(styled(block.text, colors), style = headingStyle(block.level))

                is Block.Code -> Surface(
                    Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = colors.codeBackground,
                ) {
                    Text(
                        block.text,
                        Modifier.horizontalScroll(rememberScrollState()).padding(12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        fontFamily = FontFamily.Monospace,
                        softWrap = false,
                    )
                }

                is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for ((index, item) in block.items.withIndex()) {
                        Row {
                            Text(
                                block.first?.let { "${it + index}." } ?: "•",
                                Modifier.widthIn(min = 24.dp).padding(end = 8.dp),
                                style = MaterialTheme.typography.bodyLarge,
                            )
                            Blocks(item)
                        }
                    }
                }

                is Block.Quote -> {
                    val bar = MaterialTheme.colorScheme.outlineVariant
                    Blocks(
                        block.blocks,
                        Modifier
                            .drawBehind {
                                val width = 3.dp.toPx()
                                drawLine(bar, Offset(width / 2, 0f), Offset(width / 2, size.height), width)
                            }
                            .padding(start = 12.dp),
                    )
                }

                Block.Rule -> HorizontalDivider()
            }
        }
    }
}

@Composable
private fun headingStyle(level: Int): TextStyle =
    when (level) {
        1 -> MaterialTheme.typography.headlineSmall
        2 -> MaterialTheme.typography.titleLarge
        else -> MaterialTheme.typography.titleMedium
    }

private fun styled(inlines: List<Inline>, colors: InlineColors): AnnotatedString =
    buildAnnotatedString { append(inlines, colors) }

private fun AnnotatedString.Builder.append(inlines: List<Inline>, colors: InlineColors) {
    for (inline in inlines) {
        when (inline) {
            is Inline.Text -> append(inline.text)

            is Inline.Code -> {
                val style = SpanStyle(fontFamily = FontFamily.Monospace, background = colors.codeBackground)
                withStyle(style) { append(inline.text) }
            }

            is Inline.Strong -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(inline.children, colors) }

            is Inline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(inline.children, colors) }

            is Inline.Strike -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) {
                append(inline.children, colors)
            }

            is Inline.Link -> {
                val style = SpanStyle(color = colors.link, textDecoration = TextDecoration.Underline)
                withLink(LinkAnnotation.Url(inline.url, TextLinkStyles(style))) { append(inline.children, colors) }
            }

            Inline.Break -> append('\n')
        }
    }
}
