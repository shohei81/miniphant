package dev.miniphant.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RippleConfiguration
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import android.graphics.Bitmap
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.miniphant.app.ThemeChoice

/**
 * The colours of one theme. Two values make it: the background and the ink.
 * Every fill, line and lesser text is the ink at an opacity. Two more are
 * signals and nothing else: [attention] says something waits for the user,
 * [danger] that something failed or that a button ends something.
 */
@Immutable
class Palette(
    val background: Color,
    /** The composer and sheets. */
    val raised: Color,
    val ink: Color,
    secondary: Float,
    tertiary: Float,
    fill: Float,
    pressed: Float,
    line: Float,
    val attention: Color,
    val danger: Color,
    /** Inside the diff view only: the text and line fill of an added line, then of a removed one. */
    val diffAdded: Color,
    val diffAddedLine: Color,
    val diffRemoved: Color,
    val diffRemovedLine: Color,
    /** The DeepSeek Blue accent, and what sits on it. */
    val accent: Color,
    /** A quiet accent wash: selected rows, inline emphasis. */
    val accentSoft: Color,
    val onAccent: Color,
    /** The tray the segmented tabs sit in, and the tab that is chosen. */
    val tabTray: Color,
    val activeTab: Color,
    /** A firmer hairline for a tab that must read apart from its tray. */
    val borderStrong: Color,
    /** The user's own message. */
    val userBubble: Color,
    /** A code block's surface. */
    val codeBackground: Color,
    /** A quiet card, e.g. usage meters. */
    val cardFill: Color,
) {
    /** Second lines, labels, tool steps, unselected tabs. */
    val secondary = ink.copy(alpha = secondary)

    /** Placeholders and what is switched off. */
    val tertiary = ink.copy(alpha = tertiary)

    /** A selected tab, the user's message, default buttons, wells. */
    val fill = ink.copy(alpha = fill)

    /** The above while pressed, and the track of a switch that is off. */
    val fillPressed = ink.copy(alpha = pressed)

    /** Outlines of cards and fields, dividers. */
    val line = ink.copy(alpha = line)

    /** The sidebar's surface: the ink at 2.5 % over the background. */
    val sidebar = ink.copy(alpha = 0.025f).compositeOver(background)

    /** The label on [danger], and the knob of a switch that is off. */
    val onDanger = White

    /** Light ink on a dark background: the composer's lift changes with it. */
    val dark = ink.luminance() > 0.5f
}

private val White = Color(0xFFFFFFFF)

private val LightPalette = Palette(
    background = Color(0xFFFFFFFF),
    raised = Color(0xFFFFFFFF),
    ink = Color(0xFF0F1115),
    secondary = 0.56f,
    tertiary = 0.36f,
    fill = 0.05f,
    pressed = 0.09f,
    line = 0.10f,
    attention = Color(0xFFF59E0B),
    danger = Color(0xFFEF4444),
    diffAdded = Color(0xFF16A34A),
    diffAddedLine = Color(0xFFE6FAED),
    diffRemoved = Color(0xFFDC2626),
    diffRemovedLine = Color(0xFFFEE2E2),
    accent = Color(0xFF4176E6),
    accentSoft = Color(0xFFE4EDFD),
    onAccent = Color(0xFFFFFFFF),
    tabTray = Color(0xFFEEF1F5),
    activeTab = Color(0xFFFFFFFF),
    borderStrong = Color(0x240F1115),
    userBubble = Color(0xFFEBF1FC),
    codeBackground = Color(0xFFF3F5F8),
    cardFill = Color(0xFFF8FAFC),
)

private val DarkPalette = Palette(
    background = Color(0xFF151517),
    raised = Color(0xFF28292C),
    ink = Color(0xFFF5F7FA),
    secondary = 0.60f,
    tertiary = 0.40f,
    fill = 0.09f,
    pressed = 0.15f,
    line = 0.15f,
    attention = Color(0xFFF7AD31),
    danger = Color(0xFFF25A5A),
    diffAdded = Color(0xFF4ED17E),
    diffAddedLine = Color(0xFF1D3326),
    diffRemoved = Color(0xFFF25A5A),
    diffRemovedLine = Color(0xFF3A1E1E),
    accent = Color(0xFF7AAAFF),
    accentSoft = Color(0xFF283142),
    onAccent = Color(0xFF0F1115),
    tabTray = Color(0xFF222326),
    activeTab = Color(0xFF34363A),
    borderStrong = Color(0x2BFFFFFF),
    userBubble = Color(0xFF252F42),
    codeBackground = Color(0xFF1D1E22),
    cardFill = Color(0xFF1E1F22),
)

/**
 * A procedural grain, made once and tiled: a 128×128 bitmap of faint speckles
 * repeated by a shader, so drawing it costs no allocation per frame. Light
 * themes get dark grain, dark themes light grain.
 */
private val grainTiles: Map<Boolean, ImageBitmap> by lazy {
    mapOf(true to grainTile(dark = true), false to grainTile(dark = false))
}

private val grainBrushes: Map<Boolean, Brush> by lazy {
    grainTiles.mapValues { (_, tile) ->
        val shader = ImageShader(tile, TileMode.Repeated, TileMode.Repeated)
        object : ShaderBrush() {
            override fun createShader(size: Size): Shader = shader
        }
    }
}

private fun grainTile(dark: Boolean): ImageBitmap {
    val size = 128
    val pixels = IntArray(size * size)
    var state = if (dark) 0x2545F4914F6CDD1DL else 0x9E3779B97F4A7C15uL.toLong()
    val speck = if (dark) 0xFFFFFFFF.toInt() else 0xFF000000.toInt()
    for (i in pixels.indices) {
        state = state * 6364136223846793005L + 1442695040888963407L
        val value = (state ushr 56).toInt() and 0xFF
        pixels[i] = if (value < 34) speck else 0x00000000
    }
    return Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888).asImageBitmap()
}

/** A subtle tactile grain over whatever [Modifier] draws, from a cached tiled shader. */
fun Modifier.tactileGrain(dark: Boolean, alpha: Float = if (dark) 0.045f else 0.032f): Modifier =
    drawWithContent {
        drawContent()
        drawRect(brush = grainBrushes.getValue(dark), alpha = alpha)
    }

/**
 * A style of [size] on lines of [line], both in sp. The line keeps its full
 * height around a single line too, so that a row is as tall as its lines say.
 */
private fun text(
    size: Double,
    line: Double,
    weight: FontWeight = FontWeight.Normal,
    family: FontFamily? = null,
) = TextStyle(
    fontSize = size.sp,
    lineHeight = line.sp,
    fontWeight = weight,
    fontFamily = family,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
)

/**
 * The text styles. The system's font throughout; monospace only for code,
 * JSON, commands and terminal text. Weight tells levels apart, not size.
 */
@Immutable
class Type {
    /** Content and the first line of a row. */
    val body = text(16.0, 23.0, FontWeight.Normal)

    /** A card's title, a heading inside an answer. */
    val strong = body.copy(fontWeight = FontWeight.SemiBold)

    /** The second line of a row, tool steps, tabs, hints. */
    val second = text(14.0, 21.0, FontWeight.Normal)

    /** Section headers, the label above a field, the line under a card's title. */
    val label = text(13.0, 19.0, FontWeight.Normal)

    /** The name of a home destination in the top bar. */
    val screenTitle = text(22.0, 28.0, FontWeight.SemiBold)

    /** The name in the top bar of a detail screen, and a dialog's title. */
    val barTitle = text(17.0, 22.0, FontWeight.SemiBold)
    val barSecond = text(13.0, 17.0, FontWeight.Normal)

    val button = text(14.0, 21.0, FontWeight.Medium)
    val buttonSmall = button

    /** Under a destination in the bottom bar. */
    val destination = text(11.5, 14.0, FontWeight.Normal)

    /** Under a round button of a call. */
    val caption = text(12.0, 16.0, FontWeight.Normal)

    /** Code, JSON and commands, in a well. */
    val code = text(12.5, 20.0, family = FontFamily.Monospace)

    /** What a session's terminal shows. */
    val terminal = text(12.0, 20.0, family = FontFamily.Monospace)

    /** Who a call is with. */
    val callName = text(28.0, 36.0, FontWeight.SemiBold)

    /** How a call stands, and what the user last said on it. */
    val callSecond = text(15.0, 21.0, FontWeight.Normal)

    /** What the bot is saying on a call. */
    val callReply = text(18.0, 26.0, FontWeight.Normal)
}

/** The only distances between and inside things. */
@Suppress("unused")
object Spaces {
    val x2 = 2.dp
    val x4 = 4.dp
    val x6 = 6.dp
    val x8 = 8.dp
    val x10 = 10.dp
    val x12 = 12.dp
    val x14 = 14.dp
    val x16 = 16.dp
    val x20 = 20.dp
    val x24 = 24.dp
    val x32 = 32.dp
    val x48 = 48.dp
}

/** One scale, chosen by the height of the thing. The send button is round; nothing else is a pill. */
object Radii {
    /** Under 20 tall: inline code, key caps. */
    val small = 4.dp

    /** 20–31 tall. */
    val tab = 8.dp

    /** 32–48 tall: buttons, tabs, icon buttons, selects, fields, rows, wells. */
    val control = 12.dp

    /** Grouped content: theme tiles. */
    val tile = 16.dp

    /** Cards, settings groups, the user's message. */
    val card = 20.dp
    val composer = 24.dp

    /** Sheets and dialogs. */
    val sheet = 28.dp

    /** Switches and progress tracks: as round as their height allows. */
    const val ROUND = 50
}

object Sizes {
    val none = 0.dp

    /** Outlines and dividers: a hairline, the thinnest pixel. */
    val line = Dp.Hairline

    /** The outline of a card that must hold up next to a fill. */
    val cardLine = 1.dp

    val row = 68.dp

    /** A row of a list: one line. */
    val itemRow = 52.dp
    val topBar = 56.dp
    val bottomBar = 64.dp
    val iconButton = 44.dp
    val icon = 22.dp
    val destinationIcon = 23.dp
    val smallIcon = 16.dp
    val button = 44.dp
    val buttonSmall = 36.dp
    val tab = 36.dp
    val field = 48.dp
    val select = 36.dp
    val settingsRow = 52.dp
    val composer = 50.dp
    val send = 36.dp

    /** The dot of a mark in a row. */
    val mark = 9.dp

    /** The dot on the Inbox destination, and the ring that sets it off from the icon. */
    val dot = 8.dp
    val dotRing = 2.dp
    val spinner = 15.dp
    val spinnerStroke = 1.5.dp

    /** What a row keeps free for its mark, whether or not it has one. */
    val markSlot = 16.dp
    val switchWidth = 36.dp
    val switchHeight = 22.dp
    val knob = 18.dp
    val knobShadow = 1.dp
    val menuShadow = 3.dp

    /** The round buttons of a call. */
    val round = 64.dp
    val roundIcon = 24.dp
    val bars = 72.dp
    val bar = 5.dp

    /** How tall the exact input in a card may get before it scrolls. */
    val wellMax = 160.dp

    /** How tall what an approval would act on may be shown. */
    val pictureMax = 240.dp

    /** How wide a dialog may get. */
    val sheet = 360.dp
    val quoteBar = 2.dp
    val amountField = 96.dp

    /** The track of a transfer's progress. */
    val progress = 4.dp

    /** The field that takes the place of a bar's title during a search. */
    val searchField = 40.dp
}

/** Everything a screen may use to draw itself. Screens hold no colour, type size, radius or distance of their own. */
object Theme {
    val colors: Palette
        @Composable @ReadOnlyComposable
        get() = LocalPalette.current
    val type = Type()
    val space = Spaces
    val radius = Radii
    val size = Sizes

    /** What is switched off, or stale, keeps its colour and loses half its presence. */
    const val DIMMED = 0.5f

    /** How much of the width the user's own message may take. */
    const val BUBBLE_SHARE = 0.84f
}

private val LocalPalette = staticCompositionLocalOf { LightPalette }

/** Whether this choice means the dark theme right now. */
@Composable
@ReadOnlyComposable
fun ThemeChoice.isDark(): Boolean =
    when (this) {
        ThemeChoice.System -> isSystemInDarkTheme()
        ThemeChoice.Light -> false
        ThemeChoice.Dark -> true
    }

/**
 * Black on white, or white on black. Material stays underneath for how
 * things behave; what it would draw is mapped to the palette, so that no
 * surface is tinted or raised, and a press shows as the ink at a low
 * opacity.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MiniphantTheme(dark: Boolean, content: @Composable () -> Unit) {
    val palette = if (dark) DarkPalette else LightPalette
    val type = Theme.type
    MaterialTheme(
        colorScheme = palette.scheme(dark),
        shapes = Shapes(
            extraSmall = RoundedCornerShape(Radii.tab),
            small = RoundedCornerShape(Radii.control),
            medium = RoundedCornerShape(Radii.control),
            large = RoundedCornerShape(Radii.card),
            extraLarge = RoundedCornerShape(Radii.sheet),
        ),
        typography = Typography(
            displayLarge = type.callName,
            displayMedium = type.callName,
            displaySmall = type.callName,
            headlineLarge = type.screenTitle,
            headlineMedium = type.screenTitle,
            headlineSmall = type.screenTitle,
            titleLarge = type.barTitle,
            titleMedium = type.strong,
            titleSmall = type.buttonSmall,
            bodyLarge = type.body,
            bodyMedium = type.second,
            bodySmall = type.label,
            labelLarge = type.buttonSmall,
            labelMedium = type.label,
            labelSmall = type.caption,
        ),
    ) {
        CompositionLocalProvider(
            LocalPalette provides palette,
            LocalContentColor provides palette.ink,
            LocalTextStyle provides type.body,
            // In ink, at the low opacity Material gives a press.
            LocalRippleConfiguration provides RippleConfiguration(color = palette.ink),
            LocalTextSelectionColors provides TextSelectionColors(
                handleColor = palette.ink,
                backgroundColor = palette.fillPressed,
            ),
            content = content,
        )
    }
}

/** Material's roles in the palette's terms: one surface, one ink, and the two signals. */
private fun Palette.scheme(dark: Boolean): ColorScheme =
    (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = ink,
        onPrimary = background,
        primaryContainer = fill,
        onPrimaryContainer = ink,
        inversePrimary = background,
        secondary = ink,
        onSecondary = background,
        secondaryContainer = fill,
        onSecondaryContainer = ink,
        tertiary = ink,
        onTertiary = background,
        tertiaryContainer = fill,
        onTertiaryContainer = ink,
        background = background,
        onBackground = ink,
        surface = background,
        onSurface = ink,
        surfaceVariant = fill,
        onSurfaceVariant = secondary,
        surfaceTint = Color.Transparent,
        inverseSurface = ink,
        inverseOnSurface = background,
        error = danger,
        onError = onDanger,
        errorContainer = background,
        onErrorContainer = danger,
        outline = line,
        outlineVariant = line,
        surfaceBright = background,
        surfaceDim = background,
        surfaceContainer = background,
        surfaceContainerHigh = background,
        surfaceContainerHighest = background,
        surfaceContainerLow = background,
        surfaceContainerLowest = background,
    )
