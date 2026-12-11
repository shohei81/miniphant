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

/** What a session shows: its conversation, or its terminal. [key] is how the choice is written down. */
enum class SessionView(val key: String, @param:StringRes val label: Int) {
    Chat("chat", R.string.bot_chat),
    Terminal("terminal", R.string.session_terminal),
    ;

    companion object {
        fun of(key: String?): SessionView = entries.find { it.key == key } ?: Chat

        /**
         * What a session shows: what was [chosen] on its screen, else what sessions [open] in; only the
         * terminal when the hub cannot read the session's conversation.
         */
        fun shown(chosen: SessionView?, open: SessionView, chat: Boolean): SessionView =
            if (chat) chosen ?: open else Terminal
    }
}

/** How the app looks, as far as the user chose it. Kept in the app's preferences. */
class Appearance(context: Context) {
    private val stored = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
    private val choice = MutableStateFlow(ThemeChoice.of(stored.getString(THEME, null)))
    private val usage = MutableStateFlow(stored.getBoolean(USAGE, true))
    private val opening = MutableStateFlow(SessionView.of(stored.getString(SESSION_VIEW, null)))

    val theme: StateFlow<ThemeChoice> = choice.asStateFlow()

    /** Whether the Sessions tab shows how much of each engine's usage windows is left. */
    val showsUsage: StateFlow<Boolean> = usage.asStateFlow()

    /** What a session shows first. */
    val sessionView: StateFlow<SessionView> = opening.asStateFlow()

    fun setTheme(theme: ThemeChoice) {
        stored.edit { putString(THEME, theme.key) }
        choice.value = theme
    }

    fun setShowsUsage(shown: Boolean) {
        stored.edit { putBoolean(USAGE, shown) }
        usage.value = shown
    }

    fun setSessionView(view: SessionView) {
        stored.edit { putString(SESSION_VIEW, view.key) }
        opening.value = view
    }

    private companion object {
        const val THEME = "theme"
        const val USAGE = "usage"
        const val SESSION_VIEW = "sessionView"
    }
}
