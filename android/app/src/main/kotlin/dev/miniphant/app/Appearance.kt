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

/** How the app looks, as far as the user chose it. Kept in the app's preferences. */
class Appearance(context: Context) {
    private val stored = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
    private val choice = MutableStateFlow(ThemeChoice.of(stored.getString(THEME, null)))

    val theme: StateFlow<ThemeChoice> = choice.asStateFlow()

    fun setTheme(theme: ThemeChoice) {
        stored.edit { putString(THEME, theme.key) }
        choice.value = theme
    }

    private companion object {
        const val THEME = "theme"
    }
}
