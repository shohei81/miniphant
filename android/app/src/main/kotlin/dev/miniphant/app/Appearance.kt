package dev.miniphant.app

import android.content.Context
import androidx.annotation.StringRes
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Which theme the app shows. [key] is how the choice is written down. */
enum class ThemeChoice(val key: String, @param:StringRes val label: Int) {
    System("system", R.string.theme_system),
    Light("light", R.string.theme_light),
    Dark("dark", R.string.theme_dark),
    ;

    companion object {
        fun of(key: String?): ThemeChoice = entries.find { it.key == key } ?: System
    }
}

/** Which language the app speaks. [key] is how the choice is written down; a null [tag] follows the system. */
enum class LanguageChoice(val key: String, val tag: String?, @param:StringRes val label: Int) {
    System("system", null, R.string.language_system),
    English("en", "en", R.string.language_english),
    Japanese("ja", "ja", R.string.language_japanese),
    ;

    companion object {
        fun of(key: String?): LanguageChoice = entries.find { it.key == key } ?: System
    }
}

/** How the app looks and speaks, as far as the user chose it. Kept in the app's preferences. */
class Appearance(context: Context) {
    private val stored = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
    private val choice = MutableStateFlow(ThemeChoice.of(stored.getString(THEME, null)))
    private val usage = MutableStateFlow(stored.getBoolean(USAGE, true))
    private val languageChoice = MutableStateFlow(LanguageChoice.of(stored.getString(LANGUAGE, null)))

    val theme: StateFlow<ThemeChoice> = choice.asStateFlow()

    /** Whether the Sessions tab shows how much of each engine's usage windows is left. */
    val showsUsage: StateFlow<Boolean> = usage.asStateFlow()

    val language: StateFlow<LanguageChoice> = languageChoice.asStateFlow()

    fun setTheme(theme: ThemeChoice) {
        stored.edit { putString(THEME, theme.key) }
        choice.value = theme
    }

    fun setShowsUsage(shown: Boolean) {
        stored.edit { putBoolean(USAGE, shown) }
        usage.value = shown
    }

    fun setLanguage(language: LanguageChoice) {
        stored.edit { putString(LANGUAGE, language.key) }
        languageChoice.value = language
    }

    private companion object {
        const val THEME = "theme"
        const val USAGE = "usage"
        const val LANGUAGE = "language"
    }
}
