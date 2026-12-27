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
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.miniphant.app.ThemeChoice
import uniffi.mphant_ffi.ColorPalette
import uniffi.mphant_ffi.TerminalColors
import uniffi.mphant_ffi.colorPalette

/**
 * The colours of the app, as `docs/visual-design.md` lists them. The client
 * core mixes them from the terminal theme the user chose, so that a terminal stands on the same ground as everything else. All
 * are opaque and work on [background] and on [raised] alike.
 */
@Immutable
class Palette(
    /** The theme of the terminals that stand on the same ground. */
    val terminal: TerminalColors,
    mixed: ColorPalette,
) {
    val dark = mixed.dark
    val background = mixed.background.opaque
    val ink = mixed.ink.opaque

    /** Second lines, steps, unselected tabs, details, icons. */
    val secondary = mixed.secondary.opaque

    /** Placeholders, ages, line numbers, what is switched off. */
    val tertiary = mixed.tertiary.opaque

    /** Panels: the composer, cards of questions, offers, sheets. */
    val raised = mixed.raised.opaque

    /** Cards in a page: settings, machines, tables, agents to start. */
    val card = mixed.card.opaque
    val code = mixed.code.opaque

    /** Selected rows and tabs, keys, default buttons. */
    val fill = mixed.fill.opaque

    /** The above while pressed, a match of a search, the track of a switch that is off. */
    val fillPressed = mixed.pressed.opaque

    /** Dividers and outlines. */
    val line = mixed.line.opaque

    /** The user's own message. */
    val bubble = mixed.bubble.opaque

    /** The primary button, focus, links; and what sits on it. */
    val accent = mixed.accent.opaque
    val onAccent = mixed.onAccent.opaque

    /** What is chosen among several, and the selection in a text. */
    val accentSoft = mixed.accentSoft.opaque

    /** Something waits for the user: a dot, the shield of an approval. */
    val attention = mixed.attention.opaque

    /** The same where it is text. */
    val attentionText = mixed.modeProgram.opaque

    /** Something failed, or a button ends or refuses something. */
    val danger = mixed.danger.opaque

    /** What was added, and a machine that is there; what is behind an added line; then of a removed one. */
    val added = mixed.added.opaque
    val addedLine = mixed.addedLine.opaque
    val removed = mixed.removed.opaque
    val removedLine = mixed.removedLine.opaque

    /** For the series of a chart an agent draws; the last two are the theme's magenta and cyan. */
    val series = listOf(accent, added, attention, danger, terminal.ansi[5].opaque, terminal.ansi[6].opaque)
}

private val UInt.opaque: Color get() = Color(toInt() or (0xFF shl 24))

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
    /** Content, the first line of a row, what is written. */
    val body = text(16.0, 23.0)

    /** A session's name, a card's question, a heading inside an answer. */
    val strong = body.copy(fontWeight = FontWeight.SemiBold)

    /** A step of the timeline, what an agent says about its question, a row's value. */
    val step = text(15.0, 21.0)

    /** The second line of a session, tabs, chips, hints, a folded turn. */
    val second = text(14.0, 20.0)

    /** The name of a section, a setting's second line, ages. */
    val label = text(13.0, 18.0)

    /** What a page without anything else is about. */
    val pageTitle = text(20.0, 26.0, FontWeight.SemiBold)

    /** Six digits, the same on two screens. */
    val digits = text(52.0, 64.0, FontWeight.SemiBold).copy(letterSpacing = 0.04.em, fontFeatureSettings = "tnum")

    /** The name in a header, a sheet's and a question's title. */
    val barTitle = text(17.0, 22.0, FontWeight.SemiBold)

    val button = text(16.0, 22.0, FontWeight.Medium)
    val buttonSmall = text(14.0, 20.0, FontWeight.Medium)

    /** A tag, a name under an icon. */
    val caption = text(12.0, 16.0)

    /** Code, JSON and commands, in a well. */
    val code = text(13.0, 19.0, family = FontFamily.Monospace)

    /** Files, changes, a step's output, what stands beside a terminal. */
    val terminal = text(12.0, 18.0, family = FontFamily.Monospace)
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
    val x18 = 18.dp
    val x20 = 20.dp
    val x24 = 24.dp
    val x32 = 32.dp
    val x48 = 48.dp

    /** Beside an icon of a row: 16, the icon, 14. */
    val x50 = 50.dp
}

/** What has which corners. Capsules, chips and round buttons are [ROUND]. */
object Radii {
    /** Keys and inline code. */
    val small = 4.dp

    /** Code blocks, keys of the row, the chosen part of a switch. */
    val control = 8.dp

    /** Buttons, fields, switches of words, the tile of a session, a menu's items. */
    val field = 12.dp

    /** Panels, cards, the user's message. */
    val panel = 16.dp

    /** Switches: as round as their height allows. */
    const val ROUND = 50
}

object Sizes {
    val none = 0.dp

    /** Outlines and dividers. */
    val line = 0.5.dp

    /** The line of a heading with a button at its end. */
    val heading = 30.dp

    /** The outline of what can be chosen, such as a filter. */
    val outline = 1.dp

    /** The outline of what is chosen among tiles. */
    val chosenLine = 2.dp

    val row = 52.dp
    val sessionRow = 60.dp
    val topBar = 56.dp
    val iconButton = 44.dp
    val icon = 22.dp

    /** The icon of a row, a menu's item, a title. */
    val rowIcon = 20.dp

    /** The icon of a step, of what stands at the end of a row, in a field. */
    val stepIcon = 18.dp

    /** The icon in a line of small text. */
    val smallIcon = 16.dp

    /** What stands over an empty page. */
    val emptyIcon = 40.dp
    val button = 48.dp

    /** A button in a card of Home. */
    val buttonCard = 44.dp
    val buttonSmall = 36.dp
    val field = 44.dp
    val chip = 32.dp

    /** Where an answer in the user's own words is written, and the button that sends it. */
    val ownWords = 72.dp
    val sendWords = 104.dp

    /** One of the icons to switch between two pages, and one part of a switch of words. */
    val switchIcon = 44.dp
    val switchPart = 32.dp
    val send = 36.dp

    /** A file sent along: how tall its tile is, how wide a picture may be, how wide a name, and what takes the finger to leave it out. */
    val file = 56.dp
    val fileLeast = 40.dp
    val fileMost = 96.dp
    val fileNamed = 220.dp
    val removeArea = 32.dp

    /** Four rows of offers and a half, so that it shows there are more. */
    val offers = 234.dp

    /** A key of the row under a terminal, and the least it may be wide where the row is shared evenly. */
    val key = 40.dp
    val capLeast = 34.dp

    /** The dot of a mark in a row. */
    val mark = 8.dp
    val spinner = 15.dp
    val spinnerStroke = 1.5.dp

    /** What a row keeps free for its mark. */
    val markSlot = 16.dp
    val switchWidth = 48.dp
    val switchHeight = 28.dp
    val knob = 20.dp
    val knobOff = 14.dp
    val menu = 248.dp

    /** A menu whose items say something at their right, too. */
    val menuWide = 300.dp
    val menuItem = 48.dp
    val menuShadow = 6.dp

    /** A step in the timeline. */
    val step = 36.dp

    /** The tile a session begins with. */
    val tile = 40.dp

    /** One action behind a row that is pulled aside. */
    val swipe = 76.dp

    /** The most a row's value may take beside what it is. */
    val value = 160.dp

    /** The handle of a sheet. */
    val handle = 36.dp
    val handleHeight = 4.dp

    /** From this height on a question has a part for its answers, apart from what they are about. */
    val askParts = 320.dp

    /** With less than this over the keyboard, a screen's bar leaves its place to what is written. */
    val overKeyboard = 240.dp

    /** The bars that show how much is left. */
    val bar = 4.dp

    /** The app's own mark on a page of its own. */
    val brand = 72.dp

    /** A tile that shows a theme, and how tall it is in a list. */
    val theme = 64.dp
    val themeRow = 28.dp

    /** The tile over what a page or a sheet is about, and its icon; the large one is as [brand]. */
    val badge = 56.dp
    val badgeIcon = 28.dp
    val badgeIconLarge = 36.dp

    /** The frame a code is held in, over the camera's picture. */
    val finder = 240.dp
    val finderLine = 3.dp

    /** The field of a port beside its host. */
    val port = 84.dp

    /** How tall a drawing's source may get before it scrolls. */
    val pictureMax = 280.dp

    /** How wide a dialog may get. */
    val sheet = 360.dp
    val quoteBar = 2.dp

    /** How wide a table's column gets before its text wraps. */
    val tableColumn = 260.dp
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

    /** The same for numbers that may be others by now. */
    const val OLD = 0.55f

    /** How dark what is behind a sheet becomes. */
    const val SCRIM = 0.32f

    /** How much of the width the user's own message may take. */
    const val BUBBLE_SHARE = 0.84f
}

/**
 * The app is locked: whatever has a window of its own, a sheet, a dialog or a
 * menu, stays closed, as it could come up over the lock. It is there again afterwards.
 */
val LocalLocked = staticCompositionLocalOf { false }

private val LocalPalette = staticCompositionLocalOf<Palette> { error("no theme") }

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
 * The app's type, and its colours beside a terminal of [colors]. Material stays underneath for how
 * things behave; what it would draw is mapped to the palette, so that no
 * surface is tinted or raised, and a press shows as the ink at a low
 * opacity.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MiniphantTheme(colors: TerminalColors, content: @Composable () -> Unit) {
    val palette = remember(colors) { Palette(colors, colorPalette(colors)) }
    val type = Theme.type
    MaterialTheme(
        colorScheme = palette.scheme(),
        shapes = Shapes(
            extraSmall = RoundedCornerShape(Radii.control),
            small = RoundedCornerShape(Radii.control),
            medium = RoundedCornerShape(Radii.field),
            large = RoundedCornerShape(Radii.panel),
            extraLarge = RoundedCornerShape(Radii.panel),
        ),
        typography = Typography(
            displayLarge = type.pageTitle,
            displayMedium = type.pageTitle,
            displaySmall = type.pageTitle,
            headlineLarge = type.pageTitle,
            headlineMedium = type.pageTitle,
            headlineSmall = type.pageTitle,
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
private fun Palette.scheme(): ColorScheme =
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
        onError = onAccent,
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
