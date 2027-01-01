package dev.miniphant.app.ui

import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Base64
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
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
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.net.toUri
import dev.miniphant.app.HubRepository
import dev.miniphant.app.Markdown
import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Markdown.Inline
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.decodePicture
import dev.miniphant.app.isPage
import dev.miniphant.app.isPicture
import dev.miniphant.app.ownPort
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Picture as DrawnPicture
import uniffi.mphant_ffi.RenderPalette
import uniffi.mphant_ffi.markdownPieces
import uniffi.mphant_ffi.renderMath
import uniffi.mphant_ffi.renderSvg

/** Reads the files of the machine a text on screen comes from, such as the pictures it names. */
fun interface Files {
    /** The bytes of the file at [path], or null when it cannot be had. */
    suspend fun read(path: String): ByteArray?
}

/** The files of a session, as its agent names them. */
class SessionFiles(private val hubs: HubRepository, private val session: SessionKey) : Files {
    override suspend fun read(path: String): ByteArray? =
        try {
            hubs.download(session, path)
        } catch (_: HubException) {
            null
        }

    // Pictures are kept by where they come from.
    override fun toString(): String = "${session.machineId}/${session.sessionId}"
}

val LocalFiles = staticCompositionLocalOf { Files { null } }

/**
 * Shows Markdown as plain text on the background, in [style]. Headings are
 * heavier, code is monospace in a bordered card with a language label and
 * copy button, links are accent-underlined. Tables scroll sideways;
 * formulas, SVG and images are drawn. Links open in the browser, those to
 * the session's machine and its HTML files as pages of the app.
 */
@Composable
fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Theme.type.body,
    highlight: Highlight? = null,
    /** What a screen reader has at the beginning. */
    first: Modifier = Modifier,
) {
    val blocks = remember(text) { parsed(text) }
    Blocks(blocks, style, modifier, highlight, first)
}

fun parsed(text: String): List<Block> = Markdown.parse(markdownPieces(text))

/** What [MarkdownText] shows of [blocks] for a search to look through: the words as they are read, not as they are written. */
fun wordsOf(blocks: List<Block>): List<String> = blocks.flatMap(::wordsOf)

private fun wordsOf(block: Block): List<String> =
    when (block) {
        is Block.Paragraph -> listOf(shown(block.text))
        is Block.Heading -> listOf(shown(block.text))
        is Block.Code -> listOf(block.text)
        is Block.Table -> (listOf(block.headers) + block.rows).flatMap { row -> row.map(::shown) }
        // Drawn, so found by nothing.
        is Block.Svg, is Block.Image, is Block.Formula, Block.Rule -> emptyList()
        is Block.Items -> block.items.flatMap(::wordsOf)
        is Block.Quote -> wordsOf(block.blocks)
    }

private fun matches(blocks: List<Block>, query: String): Int = blocks.sumOf { matches(it, query) }

private fun matches(block: Block, query: String): Int = wordsOf(block).sumOf { occurrences(it, query).size }

/**
 * [highlight] counts its current match from the start of [blocks]. A screen
 * reader stops at each of them, as what has no room on the screen is not read
 * with the rest; [first] is for the first of them.
 */
@Composable
private fun Blocks(blocks: List<Block>, style: TextStyle, modifier: Modifier = Modifier, highlight: Highlight? = null, first: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        var skipped = 0
        for ((at, block) in blocks.withIndex()) {
            val stop = if (at == 0) first else Modifier
            val here = highlight?.after(skipped)
            if (highlight != null) skipped += matches(block, highlight.query)
            when (block) {
                is Block.Paragraph -> Prose(block.text, style, stop.semantics(mergeDescendants = true) {}, here)

                is Block.Heading -> Prose(
                    block.text,
                    if (block.level == 1) Theme.type.barTitle else style.copy(fontWeight = FontWeight.SemiBold),
                    stop.semantics(mergeDescendants = true) { heading() },
                    here,
                )

                is Block.Code -> CodeBlock(block, here, stop)

                is Block.Table -> TableBlock(block, here)

                is Block.Svg -> SvgBlock(block.source)

                is Block.Image -> Picture(block.url, block.alt)

                is Block.Formula -> FormulaBlock(block.latex, style)

                is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
                    var inItems = 0
                    for ((index, item) in block.items.withIndex()) {
                        val itemHighlight = here?.after(inItems)
                        if (here != null) inItems += matches(item, here.query)
                        val own = if (index == 0) stop else Modifier
                        val done = block.done[index]
                        val line = (item.singleOrNull() as? Block.Paragraph)?.text
                        Row(
                            if (line == null) {
                                Modifier
                            } else {
                                own.semantics(mergeDescendants = true) { if (done != null) toggleableState = ToggleableState(done) }
                            },
                        ) {
                            // The selector keeps the sign from being drawn as a coloured picture.
                            val box = done?.let { if (it) "☑\uFE0E" else "☐\uFE0E" }
                            val marker = box ?: block.first?.let { "${it + index}." } ?: "•"
                            Text(
                                marker + THEN_SPACE,
                                Modifier
                                    .widthIn(min = Theme.space.x20)
                                    .padding(end = Theme.space.x4)
                                    // A box says whether it is ticked, and a dot nothing.
                                    .then(if (box != null || block.first == null) Modifier.clearAndSetSemantics {} else Modifier.readAs(marker)),
                                style = style,
                            )
                            if (line != null) Prose(line, style, highlight = itemHighlight) else Blocks(item, style, highlight = itemHighlight, first = own)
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
                        first = stop,
                    )
                }

                Block.Rule -> Line()
            }
        }
    }
}

@Composable
private fun CodeBlock(block: Block.Code, highlight: Highlight?, modifier: Modifier) {
    val context = LocalContext.current
    val shape = RoundedCornerShape(Theme.radius.control)
    Column(
        modifier
            .semantics(mergeDescendants = true) {}
            .fillMaxWidth()
            .clip(shape)
            .background(Theme.colors.code)
            .border(Theme.size.line, Theme.colors.line, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = Theme.space.x12),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) {
                DisableSelection {
                    Text(
                        block.language?.uppercase() ?: stringResource(R.string.code_label),
                        style = Theme.type.label,
                        color = Theme.colors.secondary,
                        maxLines = 1,
                    )
                }
            }
            CopyAction(stringResource(R.string.copy)) { context.copy("Miniphant", block.text) }
        }
        LinkText(
            highlighted(linked(AnnotatedString(block.text)), highlight),
            Modifier
                .horizontalScroll(rememberScrollState())
                .padding(start = Theme.space.x12, end = Theme.space.x12, bottom = Theme.space.x10),
            style = Theme.type.code,
            softWrap = false,
        )
    }
}

/** A table whose columns are as wide as their widest cell, up to a limit; one wider than the screen scrolls. */
@Composable
private fun TableBlock(block: Block.Table, highlight: Highlight?) {
    val shape = RoundedCornerShape(Theme.radius.control)
    val columns = maxOf(block.headers.size, block.rows.maxOfOrNull { it.size } ?: 0)
    Box(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .border(Theme.size.line, Theme.colors.line, shape)
            .semantics { collectionInfo = CollectionInfo(block.rows.size + 1, columns) }
            .horizontalScroll(rememberScrollState()),
        // A narrow table still fills its card.
        propagateMinConstraints = true,
    ) {
        var skipped = 0
        val rows = listOf(block.headers) + block.rows
        val found = rows.map { row ->
            row.map { cell -> highlight?.after(skipped)?.also { skipped += occurrences(shown(cell), it.query).size } }
        }
        val line = Theme.colors.line
        val fill = Theme.colors.fill
        val most = Theme.size.tableColumn
        val stroke = with(LocalDensity.current) { 1.toDp() }
        Layout(
            content = {
                for ((index, row) in rows.withIndex()) {
                    for (column in 0 until columns) {
                        Prose(
                            row.getOrNull(column).orEmpty(),
                            if (index == 0) Theme.type.second.copy(fontWeight = FontWeight.SemiBold) else Theme.type.second,
                            Modifier
                                .semantics {
                                    collectionItemInfo = CollectionItemInfo(index, 1, column, 1)
                                    if (index == 0) heading()
                                }
                                .padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
                            found[index].getOrNull(column),
                            then = if (column < columns - 1) THEN_TAB.toString() else "",
                        )
                    }
                }
                // Behind the cells: the fill of the header, and a line over every other row.
                for (index in rows.indices) {
                    Box(Modifier.background(if (index == 0) fill else line))
                }
            },
        ) { parts, constraints ->
            val cells = parts.take(rows.size * columns)
            val widths = IntArray(columns) { column ->
                rows.indices.maxOf { cells[it * columns + column].maxIntrinsicWidth(Constraints.Infinity) }.coerceAtMost(most.roundToPx())
            }
            val placed = cells.mapIndexed { index, cell -> cell.measure(Constraints(maxWidth = widths[index % columns], minWidth = widths[index % columns])) }
            val heights = IntArray(rows.size) { row -> (0 until columns).maxOf { placed[row * columns + it].height } }
            val width = maxOf(widths.sum(), constraints.minWidth)
            val backs = parts.drop(cells.size).mapIndexed { row, back ->
                back.measure(Constraints.fixed(width, if (row == 0) heights[0] else stroke.roundToPx()))
            }
            layout(width, heights.sum()) {
                var y = 0
                for (row in rows.indices) {
                    backs[row].place(0, y, zIndex = -1f)
                    var x = 0
                    for (column in 0 until columns) {
                        placed[row * columns + column].place(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                }
            }
        }
    }
}

/** Words with their formulas among them. [then] says how what follows is copied. */
@Composable
private fun Prose(inlines: List<Inline>, style: TextStyle, modifier: Modifier = Modifier, highlight: Highlight? = null, then: String = "") {
    val code = Theme.colors.fill
    val accent = Theme.colors.accent
    val density = LocalDensity.current
    val size = with(density) { style.fontSize.toDp().value }
    val color = Theme.colors.ink.rgba
    // Until it is set, and when it cannot be, a formula stands as it is written.
    val written = remember(inlines) { formulasIn(inlines) }
    val formulas = written.mapNotNull { formula -> rememberFormula(formula.latex, false, size, color)?.let { formula to it } }.toMap()
    val links = LocalPageLinks.current
    val text = remember(inlines, formulas, code, accent, links, highlight == null) { styled(inlines, Look(code, accent, formulas.keys, links, exact = highlight != null)) }
    val drawn = formulas.entries.associate { (formula, drawing) ->
        formula.latex to InlineTextContent(
            // As tall as it stands above the line of the text; what hangs below it is drawn into the space between lines.
            with(density) { Placeholder(drawing.width.dp.toSp(), drawing.baseline.dp.toSp(), PlaceholderVerticalAlign.AboveBaseline) },
        ) {
            Image(
                drawing.image,
                null,
                Modifier.wrapContentSize(Alignment.TopStart, unbounded = true).size(drawing.width.dp, drawing.height.dp),
            )
        }
    }
    // A screen reader has the formulas as they are written, and code without the marks that say where a line may end.
    val spoken = remember(inlines) { Markdown.plain(inlines) }
    LinkText(
        highlighted(text, highlight).let { if (then.isEmpty()) it else it + AnnotatedString(then) },
        if (spoken == text.text && then.isEmpty()) modifier else modifier.readAs(spoken),
        style = style,
        inlineContent = drawn,
    )
}

private fun formulasIn(inlines: List<Inline>): List<Inline.Formula> = inlines.flatMap {
    when (it) {
        is Inline.Formula -> listOf(it)
        is Inline.Strong -> formulasIn(it.children)
        is Inline.Emphasis -> formulasIn(it.children)
        is Inline.Strike -> formulasIn(it.children)
        is Inline.Link -> formulasIn(it.children)
        else -> emptyList()
    }
}

/** The formula set at [size] points, off the main thread the first time; null until then, and when it cannot be set. */
@Composable
private fun rememberFormula(latex: String, display: Boolean, size: Float, color: UInt): Drawing? {
    val scale = LocalDensity.current.density
    val key = "math|$display|$size|$color|$scale|$latex"
    var drawing by remember(key) { mutableStateOf(Drawings.get(key)) }
    LaunchedEffect(key) {
        if (drawing == null) {
            drawing = withContext(Dispatchers.Default) {
                Drawings.kept(key) { renderMath(latex, display, size, color, scale)?.let(Drawings::decode) }
            }
        }
    }
    return drawing
}

/** A formula on a line of its own, in the middle; one wider than the screen scrolls. */
@Composable
private fun FormulaBlock(latex: String, style: TextStyle) {
    val density = LocalDensity.current
    val size = with(density) { style.fontSize.toDp().value } * DISPLAY_SCALE
    val color = Theme.colors.ink.rgba
    val drawing = rememberFormula(latex, true, size, color)
    if (drawing == null) {
        Well(latex)
        return
    }
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        // A text of one drawing, so that it is selected with the others and copied as it is written.
        Text(
            remember(latex) { buildAnnotatedString { appendInlineContent(latex, "$$${latex}$$") } },
            Modifier
                .horizontalScroll(rememberScrollState())
                .padding(vertical = Theme.space.x4)
                .readAs(stringResource(R.string.math_source, latex)),
            style = style.copy(lineHeight = TextUnit.Unspecified),
            softWrap = false,
            inlineContent = mapOf(
                latex to InlineTextContent(
                    with(density) { Placeholder(drawing.width.dp.toSp(), drawing.height.dp.toSp(), PlaceholderVerticalAlign.TextCenter) },
                ) { Image(drawing.image, null, Modifier.requiredSize(drawing.width.dp, drawing.height.dp)) },
            ),
        )
    }
}

private const val DISPLAY_SCALE = 1.1f

/** Something the client core drew, in points. */
class Drawing(val image: ImageBitmap, val width: Float, val height: Float, val baseline: Float)

/** What was drawn and read last, so that scrolling back draws nothing again. */
private object Drawings {
    private val drawn = object : LruCache<String, Drawing>(limit()) {
        override fun sizeOf(key: String, value: Drawing): Int = value.image.asAndroidBitmap().byteCount
    }

    private fun limit(): Int = (Runtime.getRuntime().maxMemory() / 8).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()

    fun get(key: String): Drawing? = drawn.get(key)

    fun svg(source: String, width: Float, scale: Float, palette: RenderPalette): Drawing? =
        kept("svg|$width|$scale|${palette.fg}|$source") { renderSvg(source, width, scale, palette)?.let(::decode) }

    /** What is at [key], or what [make] makes of it; nothing is kept of a failure. */
    inline fun kept(key: String, make: () -> Drawing?): Drawing? = drawn.get(key) ?: make()?.also { drawn.put(key, it) }

    fun decode(picture: DrawnPicture): Drawing? =
        BitmapFactory.decodeByteArray(picture.png, 0, picture.png.size)
            ?.let { Drawing(it.asImageBitmap(), picture.width, picture.height, picture.baseline) }
}

/** The colour as the client core takes it: red, green, blue, opacity. */
private val Color.rgba: UInt get() = toArgb().toUInt().rotateLeft(8)

/** What an SVG may draw with: the theme's colours by name. */
@Composable
private fun renderPalette(): RenderPalette {
    val colors = Theme.colors
    return remember(colors) {
        RenderPalette(
            fg = colors.ink.rgba,
            muted = colors.secondary.rgba,
            border = colors.line.rgba,
            surface = colors.code.rgba,
            accent = colors.accent.rgba,
            success = colors.added.rgba,
            warning = colors.attention.rgba,
            error = colors.danger.rgba,
            series = colors.series.map { it.rgba },
        )
    }
}

/** An SVG the agent wrote, drawn, with the way to its source; one that cannot be drawn is its source. */
@Composable
private fun SvgBlock(source: String) {
    val context = LocalContext.current
    var sourceView by remember(source) { mutableStateOf(false) }
    val shape = RoundedCornerShape(Theme.radius.control)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .border(Theme.size.line, Theme.colors.line, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(Theme.colors.code)
                .padding(start = Theme.space.x12),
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
            CopyAction(stringResource(R.string.copy)) { context.copy("Miniphant", source) }
        }
        if (sourceView) {
            Well(source, maxHeight = Theme.size.pictureMax, wraps = true)
        } else {
            Drawn(
                key = source,
                draw = { width, scale, palette -> Drawings.svg(source, width, scale, palette) },
                description = stringResource(R.string.svg_label),
                Modifier.fillMaxWidth().padding(Theme.space.x12),
            ) { Well(source, maxHeight = Theme.size.pictureMax, wraps = true) }
        }
    }
}

/** What became of the drawing [key]; none when it could not be drawn. */
private class Made(val key: String, val drawing: Drawing?)

/** What [draw] makes for the width there is, off the main thread; [failed] when it makes nothing. A tap shows it large. */
@Composable
private fun Drawn(
    key: String,
    draw: suspend (width: Float, scale: Float, palette: RenderPalette) -> Drawing?,
    description: String?,
    modifier: Modifier,
    failed: @Composable (again: () -> Unit) -> Unit,
) {
    val palette = renderPalette()
    val scale = LocalDensity.current.density
    BoxWithConstraints(modifier, contentAlignment = Alignment.Center) {
        val width = maxWidth.value
        // A drawing that is still being written keeps its last one that could be drawn until there is another.
        var made by remember(width, palette) { mutableStateOf<Made?>(null) }
        var large by remember { mutableStateOf(false) }
        var tries by remember(key) { mutableIntStateOf(0) }
        LaunchedEffect(key, width, palette, tries) {
            val drawing = withContext(Dispatchers.Default) { draw(width, scale, palette) }
            made = Made(key, drawing ?: made?.takeIf { key.startsWith(it.key) }?.drawing)
        }
        val now = made?.takeIf { key.startsWith(it.key) }
        val shown = now?.drawing
        when {
            shown != null -> {
                Image(
                    shown.image,
                    description,
                    Modifier
                        .widthIn(max = shown.width.dp)
                        .aspectRatio(shown.width / shown.height)
                        .clip(RoundedCornerShape(Theme.radius.control))
                        .clickable(role = Role.Image) { large = true },
                )
                if (large) FullScreen(onDismiss = { large = false }) { Zoomed(shown.image, description, onDismiss = { large = false }) }
            }
            now != null -> failed {
                made = null
                tries++
            }
            else -> Loading(stringResource(R.string.image_loading), rail = Theme.size.none)
        }
    }
}

/**
 * The picture at [url]: on the web, in the text itself (`data:`), or a file
 * of the session's machine.
 */
@Composable
fun Picture(url: String, alt: String, modifier: Modifier = Modifier) {
    val files = LocalFiles.current
    val links = LocalPageLinks.current
    val served = links?.of(url).takeIf { ownPort(url) != null }
    if (links != null && served != null) {
        PillButton(stringResource(R.string.open_named, alt.ifBlank { served.short }), onClick = { links.open(served) }, modifier, small = true)
        return
    }
    // Loading one from the network tells its server that this was read, so it is loaded only when asked for.
    val host = remember(url) { url.takeIf { it.startsWith("http://", ignoreCase = true) || it.startsWith("https://", ignoreCase = true) }?.let { it.toUri().host } }
    var asked by rememberSaveable(url) { mutableStateOf(false) }
    if (host != null && !asked) {
        PillButton(stringResource(R.string.image_load, host), onClick = { asked = true }, modifier, small = true)
        return
    }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
        Drawn(
            key = url,
            draw = { width, scale, palette -> picture(url, files, width, scale, palette) },
            description = alt.ifBlank { null },
            Modifier.fillMaxWidth(),
        ) { again ->
            PillButton(stringResource(R.string.image_failed_named, alt.ifBlank { url.substringAfterLast('/').ifEmpty { url } }), again, small = true)
        }
        if (alt.isNotBlank() && !isPicture(alt)) Text(alt, style = Theme.type.label, color = Theme.colors.secondary)
    }
}

private suspend fun picture(url: String, files: Files, width: Float, scale: Float, palette: RenderPalette): Drawing? {
    val key = "file|$files|$url|$width|${palette.fg}"
    Drawings.get(key)?.let { return it }
    val bytes = bytesOf(url, files) ?: return null
    return Drawings.kept(key) {
        decodePicture(bytes)?.let {
            // No larger than its own pixels, as a photo of a screen is read best.
            Drawing(it.asImageBitmap(), it.width / scale, it.height / scale, it.height / scale)
        } ?: Drawings.svg(bytes.decodeToString(), width, scale, palette)
    }
}

/** The most a picture from the web may weigh. */
private const val WEB_BYTES = 32 * 1024 * 1024

private suspend fun bytesOf(url: String, files: Files): ByteArray? = when {
    url.startsWith("data:", ignoreCase = true) -> try {
        val (meta, data) = url.split(',', limit = 2).takeIf { it.size == 2 } ?: return null
        if (meta.endsWith(";base64", ignoreCase = true)) Base64.decode(data, Base64.DEFAULT) else Uri.decode(data).encodeToByteArray()
    } catch (_: IllegalArgumentException) {
        null
    }

    url.startsWith("https://", ignoreCase = true) || url.startsWith("http://", ignoreCase = true) -> withContext(Dispatchers.IO) {
        try {
            val connection = URL(url).openConnection() as HttpURLConnection
            connection.connectTimeout = WEB_MILLIS
            connection.readTimeout = WEB_MILLIS
            try {
                if (connection.contentLengthLong > WEB_BYTES) null else connection.inputStream.use { it.readUpTo(WEB_BYTES) }
            } finally {
                connection.disconnect()
            }
        } catch (_: IOException) {
            null
        }
    }

    else -> files.read(Uri.decode(url.removePrefix("file://")))
}

private const val WEB_MILLIS = 15_000

private fun InputStream.readUpTo(max: Int): ByteArray? {
    val out = ByteArrayOutputStream()
    val buffer = ByteArray(64 * 1024)
    while (true) {
        val count = read(buffer)
        if (count < 0) return out.toByteArray()
        out.write(buffer, 0, count)
        if (out.size() > max) return null
    }
}

/** A page over the whole screen, for a look at one thing. */
@Composable
fun FullScreen(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    if (LocalLocked.current) return
    val density = LocalDensity.current
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val view = LocalView.current
        val dark = Theme.colors.dark
        LaunchedEffect(view, dark) {
            val window = (view.parent as? DialogWindowProvider)?.window ?: return@LaunchedEffect
            val bars = WindowCompat.getInsetsController(window, view)
            bars.isAppearanceLightStatusBars = !dark
            bars.isAppearanceLightNavigationBars = !dark
        }
        CompositionLocalProvider(LocalDensity provides density) {
            Box(Modifier.fillMaxSize().background(Theme.colors.background)) { OverPages(onDismiss, content) }
        }
    }
}

/** A picture as large as there is room: a pinch or a double tap brings it closer, a tap closes it. */
@Composable
fun Zoomed(image: ImageBitmap, description: String?, onDismiss: () -> Unit) {
    var zoom by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    Box(
        Modifier
            .fillMaxSize()
            .clipToBounds()
            .pointerInput(Unit) {
                detectTapGestures(
                    onDoubleTap = {
                        zoom = if (zoom > 1f) 1f else 2.5f
                        offset = Offset.Zero
                    },
                    onTap = { onDismiss() },
                )
            }
            .pointerInput(Unit) {
                detectTransformGestures { _, pan, change, _ ->
                    zoom = (zoom * change).coerceIn(1f, 8f)
                    val reach = Offset(size.width * (zoom - 1) / 2, size.height * (zoom - 1) / 2)
                    offset = Offset(
                        (offset.x + pan.x).coerceIn(-reach.x, reach.x),
                        (offset.y + pan.y).coerceIn(-reach.y, reach.y),
                    )
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Image(
            image,
            description,
            Modifier.fillMaxSize().graphicsLayer {
                scaleX = zoom
                scaleY = zoom
                translationX = offset.x
                translationY = offset.y
            },
            contentScale = ContentScale.Fit,
        )
    }
}

/** What a formula stands for in a text that is searched, where it is found by nothing. */
private const val DRAWN = "\uFFFD"

/** What a search finds of [inlines]: the words, not the formulas. */
private fun shown(inlines: List<Inline>): String = Markdown.plain(inlines.filter { it !is Inline.Formula })

/** How words are written: [drawn] are the formulas there is a drawing of; [exact] leaves code as it is written, for a search to be found in it. */
private class Look(val code: Color, val accent: Color, val drawn: Set<Inline.Formula>, val links: PageLinks?, val exact: Boolean) {
    val link = SpanStyle(color = accent, textDecoration = TextDecoration.Underline)

    /** Inside of a link, which has no other in it. */
    fun inLink() = Look(code, accent, drawn, links = null, exact)
}

private fun styled(inlines: List<Inline>, look: Look): AnnotatedString = buildAnnotatedString { append(inlines, look) }

private fun AnnotatedString.Builder.append(inlines: List<Inline>, look: Look) {
    val mono = SpanStyle(fontFamily = FontFamily.Monospace, fontSize = 0.86.em, background = look.code)
    val links = look.links
    for (inline in inlines) {
        when (inline) {
            is Inline.Text -> append(if (links == null) AnnotatedString(inline.text) else linked(AnnotatedString(inline.text), links, look.link, files = true))

            is Inline.Code -> {
                val words = if (look.exact) inline.text else breakingInText(inline.text)
                val page = links?.ofCode(inline.text)
                withStyle(mono) {
                    if (links == null || page == null) append(words) else withLink(links.link(inline.text, page, look.link)) { append(words) }
                }
            }

            is Inline.Strong -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(inline.children, look) }

            is Inline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(inline.children, look) }

            is Inline.Strike -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) { append(inline.children, look) }

            is Inline.Link -> {
                val page = links?.of(inline.url)
                when {
                    links != null && page != null -> withLink(links.link(inline.url, page, look.link)) { append(inline.children, look.inLink()) }
                    // A file that is no page here is only named.
                    isPage(inline.url) && "://" !in inline.url -> append(inline.children, look)
                    else -> withLink(LinkAnnotation.Url(inline.url, TextLinkStyles(look.link))) { append(inline.children, look.inLink()) }
                }
            }

            is Inline.Formula -> if (inline in look.drawn) {
                appendInlineContent(inline.latex, if (look.exact) DRAWN else "$${inline.latex}$")
            } else {
                withStyle(mono) { append(inline.latex) }
            }

            // Only where it cannot stand on its own, such as in a table.
            is Inline.Image -> append(inline.alt.ifEmpty { inline.url })

            Inline.Break -> append('\n')
        }
    }
}
