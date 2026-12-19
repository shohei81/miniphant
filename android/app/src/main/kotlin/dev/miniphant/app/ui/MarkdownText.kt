package dev.miniphant.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import android.util.LruCache
import android.webkit.WebView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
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
import androidx.compose.ui.viewinterop.AndroidView
import dev.miniphant.app.Markdown
import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Markdown.Inline
import dev.miniphant.app.R
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Shows Markdown as plain text on the background, in [style]. Headings are
 * heavier, code is monospace in a bordered card with a language label and
 * copy button, links are accent-underlined. Tables scroll sideways, SVG and
 * images are rendered. Links open in the browser.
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
        is Block.Table ->
            block.headers.sumOf { occurrences(Markdown.plain(it), query).size } +
                block.rows.sumOf { row -> row.sumOf { occurrences(Markdown.plain(it), query).size } }
        is Block.Svg -> occurrences(block.source, query).size
        is Block.Image -> occurrences(block.alt, query).size
        is Block.Items -> block.items.sumOf { matches(it, query) }
        is Block.Quote -> matches(block.blocks, query)
        Block.Rule -> 0
    }

/** [highlight] counts its current match from the start of [blocks]. */
@Composable
private fun Blocks(blocks: List<Block>, style: TextStyle, modifier: Modifier = Modifier, highlight: Highlight? = null) {
    val code = Theme.colors.fill
    val accent = Theme.colors.accent
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        var skipped = 0
        for (block in blocks) {
            val here = highlight?.after(skipped)
            if (highlight != null) skipped += matches(block, highlight.query)
            when (block) {
                is Block.Paragraph -> Text(highlighted(styled(block.text, code, accent), here), style = style)

                is Block.Heading -> Text(
                    highlighted(styled(block.text, code, accent), here),
                    style = if (block.level == 1) Theme.type.barTitle else style.copy(fontWeight = FontWeight.SemiBold),
                )

                is Block.Code -> CodeBlock(block, here)

                is Block.Table -> TableBlock(block, code, accent)

                is Block.Svg -> SvgBlock(block.source)

                is Block.Image -> ImageBlock(block)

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

@Composable
private fun CodeBlock(block: Block.Code, highlight: Highlight?) {
    val context = LocalContext.current
    val copy = stringResource(R.string.copy)
    var copied by remember(block.text) { mutableStateOf(false) }
    val shape = RoundedCornerShape(Theme.radius.control)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(Theme.colors.codeBackground)
            .border(Theme.size.line, Theme.colors.line, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = Theme.space.x12, end = Theme.space.x4, top = Theme.space.x2, bottom = Theme.space.x2),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                block.language?.uppercase() ?: stringResource(R.string.code_label),
                Modifier.weight(1f),
                style = Theme.type.label,
                color = Theme.colors.secondary,
                maxLines = 1,
            )
            PillButton(
                stringResource(if (copied) R.string.copied else R.string.copy),
                onClick = {
                    context.getSystemService(ClipboardManager::class.java)
                        .setPrimaryClip(ClipData.newPlainText(copy, block.text))
                    copied = true
                },
                kind = ButtonKind.Plain,
                small = true,
            )
        }
        val body = @Composable {
            Text(
                highlighted(AnnotatedString(block.text), highlight),
                Modifier
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
                style = Theme.type.code,
                softWrap = false,
            )
        }
        SelectionContainer(content = body)
    }
}

@Composable
private fun TableBlock(block: Block.Table, code: Color, accent: Color) {
    val shape = RoundedCornerShape(Theme.radius.control)
    val columns = maxOf(block.headers.size, block.rows.maxOfOrNull { it.size } ?: 0)
    fun width() = Modifier.widthIn(min = 128.dp)
    Box(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .border(Theme.size.line, Theme.colors.line, shape)
            .horizontalScroll(rememberScrollState()),
    ) {
        Column {
            Row(Modifier.background(Theme.colors.fill)) {
                for (column in 0 until columns) {
                    val cell = block.headers.getOrNull(column).orEmpty()
                    Text(
                        styled(cell, code, accent),
                        width().padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
                        style = Theme.type.second.copy(fontWeight = FontWeight.SemiBold),
                    )
                }
            }
            for (row in block.rows) {
                Box(Modifier.fillMaxWidth().height(Theme.size.line).background(Theme.colors.line))
                Row {
                    for (column in 0 until columns) {
                        val cell = row.getOrNull(column).orEmpty()
                        Text(
                            styled(cell, code, accent),
                            width().padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
                            style = Theme.type.second,
                        )
                    }
                }
            }
        }
    }
}


@Composable
private fun SvgBlock(source: String) {
    val context = LocalContext.current
    val copy = stringResource(R.string.copy)
    var sourceView by remember(source) { mutableStateOf(false) }
    var copied by remember(source) { mutableStateOf(false) }
    val shape = RoundedCornerShape(Theme.radius.control)
    var web by remember { mutableStateOf<WebView?>(null) }
    DisposableEffect(Unit) {
        onDispose { web?.destroy() }
    }
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .border(Theme.size.line, Theme.colors.line, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(Theme.colors.fill)
                .padding(start = Theme.space.x12, end = Theme.space.x4, top = Theme.space.x2, bottom = Theme.space.x2),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.svg_label),
                Modifier.weight(1f),
                style = Theme.type.label,
                color = Theme.colors.secondary,
                maxLines = 1,
            )
            PillButton(
                stringResource(if (sourceView) R.string.svg_preview else R.string.svg_source),
                onClick = { sourceView = !sourceView },
                kind = ButtonKind.Plain,
                small = true,
            )
            PillButton(
                stringResource(if (copied) R.string.copied else R.string.copy),
                onClick = {
                    context.getSystemService(ClipboardManager::class.java)
                        .setPrimaryClip(ClipData.newPlainText(copy, source))
                    copied = true
                },
                kind = ButtonKind.Plain,
                small = true,
            )
        }
        if (sourceView) {
            Well(source, maxHeight = 280.dp, wraps = true)
        } else {
            val html = remember(source) {
                "<html><head><meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\"></head>" +
                    "<body style=\"margin:0;padding:8px;background:transparent;display:flex;justify-content:center;align-items:center;\">" +
                    sanitizeSvg(source) +
                    "</body></html>"
            }
            AndroidView(
                factory = { ctx ->
                    WebView(ctx).apply {
                        settings.javaScriptEnabled = false
                        settings.loadWithOverviewMode = true
                        settings.useWideViewPort = true
                        setBackgroundColor(android.graphics.Color.TRANSPARENT)
                        web = this
                        tag = html
                        loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
                    }
                },
                update = { view ->
                    if (view.tag != html) {
                        view.tag = html
                        view.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
                    }
                },
                modifier = Modifier.fillMaxWidth().height(220.dp),
            )
        }
    }
}

private val scriptBlock = Regex("""(?is)<script\b[^>]*>.*?</script>""")
private val scriptOpen = Regex("""(?is)<script\b[^>]*>""")
private val eventAttribute = Regex("""(?i)\son\w+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)""")
private val javascriptUrl = Regex("""(?i)javascript:""")

/** Removes scripts, inline event handlers and `javascript:` URLs from an SVG before preview. */
private fun sanitizeSvg(source: String): String =
    source
        .replace(scriptBlock, "")
        .replace(scriptOpen, "")
        .replace(eventAttribute, "")
        .replace(javascriptUrl, "")

private object ImageCache {
    private val cache = object : LruCache<String, Bitmap>(limit()) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
    }

    fun get(url: String): Bitmap? = cache.get(url)

    fun put(url: String, bitmap: Bitmap) {
        cache.put(url, bitmap)
    }

    private fun limit(): Int = (Runtime.getRuntime().maxMemory() / 8).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
}

@Composable
private fun ImageBlock(block: Block.Image) {
    val url = block.url
    var bitmap by remember(url) { mutableStateOf(ImageCache.get(url)) }
    var failed by remember(url) { mutableStateOf(false) }
    LaunchedEffect(url) {
        if (bitmap != null) return@LaunchedEffect
        val loaded = withContext(Dispatchers.IO) {
            try {
                decodeImage(url)
            } catch (_: Exception) {
                null
            }
        }
        if (loaded != null) {
            ImageCache.put(url, loaded)
            bitmap = loaded
        } else {
            failed = true
        }
    }
    val shape = RoundedCornerShape(Theme.radius.control)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .border(Theme.size.line, Theme.colors.line, shape)
            .padding(Theme.space.x8),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Theme.space.x4),
    ) {
        val picture = bitmap
        when {
            picture != null -> Image(
                picture.asImageBitmap(),
                contentDescription = block.alt.takeIf { it.isNotBlank() },
                Modifier.fillMaxWidth().heightIn(max = 280.dp),
                contentScale = ContentScale.Fit,
            )
            failed -> Text(
                stringResource(R.string.image_failed),
                Modifier.padding(vertical = Theme.space.x20),
                style = Theme.type.label,
                color = Theme.colors.secondary,
            )
            else -> Box(
                Modifier.fillMaxWidth().height(120.dp),
                contentAlignment = Alignment.Center,
            ) {
                Loading(stringResource(R.string.image_loading))
            }
        }
        if (block.alt.isNotBlank()) {
            Text(block.alt, style = Theme.type.label, color = Theme.colors.secondary)
        }
    }
}

private fun decodeImage(url: String): Bitmap? {
    if (url.startsWith("data:image/", ignoreCase = true)) {
        val comma = url.indexOf(',')
        if (comma < 0) return null
        val meta = url.substring(0, comma)
        val data = url.substring(comma + 1)
        val bytes = if (meta.contains(";base64", ignoreCase = true)) {
            Base64.decode(data, Base64.DEFAULT)
        } else {
            return null
        }
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
    }
    if (!url.startsWith("http://", ignoreCase = true) && !url.startsWith("https://", ignoreCase = true)) return null
    val connection = (URL(url).openConnection() as java.net.HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 15_000
        instanceFollowRedirects = true
    }
    return try {
        connection.inputStream.use { BitmapFactory.decodeStream(it) }
    } finally {
        connection.disconnect()
    }
}

private fun styled(inlines: List<Inline>, code: Color, accent: Color): AnnotatedString =
    buildAnnotatedString { append(inlines, code, accent) }

private fun AnnotatedString.Builder.append(inlines: List<Inline>, code: Color, accent: Color) {
    for (inline in inlines) {
        when (inline) {
            is Inline.Text -> append(inline.text)

            is Inline.Code -> withStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = code)) {
                append(inline.text)
            }

            is Inline.Strong -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(inline.children, code, accent) }

            is Inline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(inline.children, code, accent) }

            is Inline.Strike -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) {
                append(inline.children, code, accent)
            }

            is Inline.Link -> {
                val link = TextLinkStyles(SpanStyle(color = accent, textDecoration = TextDecoration.Underline))
                withLink(LinkAnnotation.Url(inline.url, link)) { append(inline.children, code, accent) }
            }

            Inline.Break -> append('\n')
        }
    }
}
