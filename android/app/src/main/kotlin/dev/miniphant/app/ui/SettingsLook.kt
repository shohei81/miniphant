package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Appearance
import dev.miniphant.app.Ground
import dev.miniphant.app.LanguageChoice
import dev.miniphant.app.R
import dev.miniphant.app.ThemeChoice
import dev.miniphant.app.colors
import dev.miniphant.app.textPoints
import dev.miniphant.app.themes
import kotlin.math.roundToInt
import uniffi.mphant_ffi.TerminalColors

/** Light or dark, in which colours, how large the text is and in which language. */
@Composable
fun LookPage(appearance: Appearance, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val theme by appearance.theme.flow.collectAsStateWithLifecycle()
    val light by appearance.light.flow.collectAsStateWithLifecycle()
    val dark by appearance.dark.flow.collectAsStateWithLifecycle()
    val points by appearance.textSize.flow.collectAsStateWithLifecycle()
    val chosen by appearance.colors.flow.collectAsStateWithLifecycle()
    val family = themes.find { it.name == chosen }
    val language by appearance.language.flow.collectAsStateWithLifecycle()
    Page(top = { DetailBar(stringResource(R.string.settings_look), onBack) }) { padding ->
        Form(padding) {
            Tiles(stringResource(R.string.theme), ThemeChoice.entries, theme, { appearance.theme.value = it }, { stringResource(it.label) }) {
                val lights = family?.colors(dark = false) ?: light.colors
                val darks = family?.colors(dark = true) ?: dark.colors
                when (it) {
                    ThemeChoice.System -> Sample(lights.background.opaque, darks.background.opaque, Theme.colors.accent)
                    ThemeChoice.Light -> Sample(lights)
                    ThemeChoice.Dark -> Sample(darks)
                }
            }
            SettingsGroup(label = null) {
                row {
                    SettingsRow(
                        stringResource(R.string.colours),
                        icon = R.drawable.ic_palette,
                        value = family?.name ?: stringResource(R.string.app_name),
                        onClick = { onPage(SettingsPage.Colours) },
                    )
                }
            }
            if (family == null) {
                Tiles(stringResource(R.string.ground_light), Ground.entries.filter { !it.dark }, light, { appearance.light.value = it }, { stringResource(it.label) }) { Sample(it.colors) }
                Column {
                    Tiles(stringResource(R.string.ground_dark), Ground.entries.filter { it.dark }, dark, { appearance.dark.value = it }, { stringResource(it.label) }) { Sample(it.colors) }
                    FormText(stringResource(R.string.ground_note), Modifier.padding(top = Theme.space.x10))
                }
            }
            SettingsGroup(stringResource(R.string.reading)) {
                row {
                    SizeRow(points.toFloat(), textPoints.first.toFloat()..textPoints.last.toFloat()) { appearance.textSize.value = it.roundToInt() }
                }
                row {
                    SelectRow(stringResource(R.string.language), stringResource(language.label), R.drawable.ic_languages) { close ->
                        for (choice in LanguageChoice.entries) {
                            MenuItem(
                                stringResource(choice.label),
                                onClick = {
                                    close()
                                    appearance.language.value = choice
                                },
                                chosen = choice == language,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** Miniphant's own colours and the themes that ship with it; a tap paints the whole app in them. */
@Composable
fun ColoursPage(appearance: Appearance, onBack: () -> Unit) {
    val theme by appearance.theme.flow.collectAsStateWithLifecycle()
    val light by appearance.light.flow.collectAsStateWithLifecycle()
    val dark by appearance.dark.flow.collectAsStateWithLifecycle()
    val chosen by appearance.colors.flow.collectAsStateWithLifecycle()
    val isDark = theme.isDark()
    Page(top = { DetailBar(stringResource(R.string.colours), onBack) }) { padding ->
        Form(padding) {
            // The lines begin at the names.
            SettingsGroup(label = null, Modifier.selectableGroup(), inset = Theme.space.x16 + Theme.size.theme + Theme.space.x14) {
                row {
                    ChoiceRow(stringResource(R.string.app_name), themes.none { it.name == chosen }, { appearance.colors.value = null }) {
                        Dots((if (isDark) dark else light).colors)
                    }
                }
                for (family in themes) {
                    row {
                        ChoiceRow(
                            family.name,
                            family.name == chosen,
                            { appearance.colors.value = family.name },
                            second = when {
                                family.light == null -> stringResource(R.string.theme_dark_only)
                                family.dark == null -> stringResource(R.string.theme_light_only)
                                else -> null
                            },
                        ) { Dots(family.colors(isDark)) }
                    }
                }
            }
        }
    }
}

/** Red, yellow, green, cyan, blue and magenta of a terminal. */
private val hues = listOf(1, 3, 2, 6, 4, 5)

/** A theme in small: its ground with a few of its colours on it. */
@Composable
private fun Dots(colors: TerminalColors) {
    Row(
        Modifier
            .size(Theme.size.theme, Theme.size.themeRow)
            .clip(Control)
            .background(colors.background.opaque)
            .border(Theme.size.line, Theme.colors.line, Control)
            .padding(horizontal = Theme.space.x6),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) { for (hue in hues) Dot(colors.ansi[hue].opaque, size = Theme.space.x6) }
}

private val UInt.opaque: Color get() = Color(toInt() or (0xFF shl 24))

@Composable
private fun Sample(colors: TerminalColors) = Sample(colors.background.opaque, colors.background.opaque, colors.foreground.opaque)

/** `Aa` in [ink] on [left] and [right], with a slanted edge between the two. */
@Composable
private fun Sample(left: Color, right: Color, ink: Color) {
    Box(
        Modifier
            .fillMaxWidth()
            .height(Theme.size.theme)
            .drawBehind {
                drawRect(left)
                if (left == right) return@drawBehind
                val slant = size.height * 0.23f
                val half = Path().apply {
                    moveTo(size.width / 2 + slant, 0f)
                    lineTo(size.width, 0f)
                    lineTo(size.width, size.height)
                    lineTo(size.width / 2 - slant, size.height)
                    close()
                }
                drawPath(half, right)
            },
        contentAlignment = Alignment.Center,
    ) { Text("Aa", Modifier.clearAndSetSemantics {}, style = Theme.type.barTitle, color = ink) }
}

/** A few looks to choose between, each on a tile that shows it. */
@Composable
private fun <T> Tiles(label: String, entries: List<T>, chosen: T, onChoose: (T) -> Unit, name: @Composable (T) -> String, sample: @Composable (T) -> Unit) {
    val haptics = LocalHapticFeedback.current
    Column {
        SectionHeader(label)
        Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            for (entry in entries) {
                val selected = entry == chosen
                Column(
                    Modifier
                        .weight(1f)
                        .clip(FieldShape)
                        .selectable(selected, role = Role.RadioButton) {
                            haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                            onChoose(entry)
                        },
                    verticalArrangement = Arrangement.spacedBy(Theme.space.x6),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Box(
                        Modifier
                            .clip(FieldShape)
                            .border(
                                if (selected) Theme.size.chosenLine else Theme.size.line,
                                if (selected) Theme.colors.accent else Theme.colors.line,
                                FieldShape,
                            ),
                    ) { sample(entry) }
                    Text(
                        name(entry),
                        style = Theme.type.second,
                        color = if (selected) Theme.colors.ink else Theme.colors.secondary,
                        textAlign = TextAlign.Center,
                    )
                }
            }
        }
    }
}

/** A size of text in points, on a slider. It takes effect when the finger lets go. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SizeRow(points: Float, range: ClosedFloatingPointRange<Float>, onChange: (Float) -> Unit) {
    val label = stringResource(R.string.text_size)
    val haptics = LocalHapticFeedback.current
    val state = remember(points) { SliderState(points, steps = (range.endInclusive - range.start).toInt() - 1, trackRange = range) }
    val size = state.value.roundToInt().toString()
    Row(
        Modifier.fillMaxWidth().heightIn(min = Theme.size.row).padding(start = Theme.space.x16, end = Theme.space.x14),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x14),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_a_large_small), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.secondary)
        Text(label, Modifier.clearAndSetSemantics {}, style = Theme.type.body)
        Slider(
            state,
            onValueChange = { at ->
                if (at.roundToInt() != state.value.roundToInt()) haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
                state.value = at.roundToInt().toFloat()
            },
            Modifier.weight(1f).semantics {
                contentDescription = label
                stateDescription = size
            },
            onValueChangeFinished = { onChange(state.value) },
            thumb = { Box(Modifier.size(Theme.size.icon).background(Theme.colors.accent, CircleShape)) },
            track = {
                val share = (state.value - range.start) / (range.endInclusive - range.start)
                Box(Modifier.fillMaxWidth().height(Theme.size.bar).clip(Round).background(Theme.colors.fillPressed)) {
                    Box(Modifier.fillMaxWidth(share.coerceIn(0f, 1f)).height(Theme.size.bar).background(Theme.colors.accent))
                }
            },
        )
        Text(size, Modifier.textWidth(Theme.space.x24).clearAndSetSemantics {}, style = Theme.type.step, color = Theme.colors.secondary, textAlign = TextAlign.End)
    }
}
