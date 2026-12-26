package dev.miniphant.app

import android.content.Context
import androidx.annotation.StringRes
import uniffi.mphant_ffi.TerminalColors
import uniffi.mphant_ffi.ThemeFamily
import uniffi.mphant_ffi.ownColors
import uniffi.mphant_ffi.themeFamilies

/** Which theme the app shows. [key] is how the choice is written down. */
enum class ThemeChoice(val key: String, @param:StringRes val label: Int) {
    System("system", R.string.theme_system),
    Light("light", R.string.theme_light),
    Dark("dark", R.string.theme_dark),
}

/** What the app and its terminals stand on, one for light and one for dark; everything else is mixed from it. */
enum class Ground(
    val key: String,
    @param:StringRes val label: Int,
    val dark: Boolean,
    val background: UInt,
    val foreground: UInt,
) {
    White("white", R.string.ground_white, false, 0xFFFFFFu, 0x0F1115u),
    Paper("paper", R.string.ground_paper, false, 0xFAF6EEu, 0x1F1B16u),
    Graphite("graphite", R.string.ground_graphite, true, 0x151517u, 0xF5F7FAu),
    Midnight("midnight", R.string.ground_midnight, true, 0x0F1424u, 0xDFE5F5u),
    Black("black", R.string.ground_black, true, 0x000000u, 0xF5F7FAu),
}

/** The colours of the app and its terminals on this ground. */
val Ground.colors: TerminalColors get() = ownColors(dark).copy(background = background, foreground = foreground)

/** The themes that ship with the app. */
val themes: List<ThemeFamily> by lazy { themeFamilies() }

/** The colours for a light or a [dark] phone, or the only ones there are. */
fun ThemeFamily.colors(dark: Boolean): TerminalColors = checkNotNull(if (dark) this.dark ?: light else light ?: this.dark)

/** The size of messages in points, over what Android's own text size makes of it. */
val textPoints = 13..22
const val USUAL_TEXT = 16

/** Which language the app speaks. [key] is how the choice is written down; a null [tag] follows the system. */
enum class LanguageChoice(val key: String, val tag: String?, @param:StringRes val label: Int) {
    System("system", null, R.string.language_system),
    English("en", "en", R.string.language_english),
    Japanese("ja", "ja", R.string.language_japanese),
}

/** How the app looks and speaks, as far as the user chose it. */
class Appearance(context: Context) {
    private val stored = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)

    val theme = stored.oneOf("theme", ThemeChoice.entries, ThemeChoice.System, ThemeChoice::key)
    val light = stored.oneOf("light", Ground.entries.filter { !it.dark }, Ground.White, Ground::key)
    val dark = stored.oneOf("dark", Ground.entries.filter { it.dark }, Ground.Graphite, Ground::key)

    /** The family of [themes], by its name, the colours are from; null for Miniphant's own, on [light] and [dark]. */
    val colors = stored.text("colors")
    val textSize = stored.number("text-points", USUAL_TEXT)
    val language = stored.oneOf("language", LanguageChoice.entries, LanguageChoice.System, LanguageChoice::key)
}
