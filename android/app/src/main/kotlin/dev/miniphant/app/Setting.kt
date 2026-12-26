package dev.miniphant.app

import android.content.SharedPreferences
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** One thing the user chose, kept in the app's preferences. */
class Setting<T>(
    private val stored: SharedPreferences,
    read: SharedPreferences.() -> T,
    private val write: SharedPreferences.Editor.(T) -> Unit,
) {
    private val chosen = MutableStateFlow(stored.read())

    val flow: StateFlow<T> = chosen.asStateFlow()

    var value: T
        get() = chosen.value
        set(value) {
            stored.edit { write(value) }
            chosen.value = value
        }
}

fun SharedPreferences.flag(key: String, default: Boolean) =
    Setting(this, { getBoolean(key, default) }, { putBoolean(key, it) })

/** A text the user chose; null while they chose none. */
fun SharedPreferences.text(key: String) =
    Setting<String?>(this, { getString(key, null) }, { if (it == null) remove(key) else putString(key, it) })

/** One of [entries], written down as [key] of it says. */
fun <T> SharedPreferences.oneOf(name: String, entries: List<T>, default: T, key: (T) -> String) =
    Setting(this, { val saved = getString(name, null); entries.find { key(it) == saved } ?: default }, { putString(name, key(it)) })

fun SharedPreferences.names(key: String) =
    // The set handed out by the preferences must not be kept.
    Setting(this, { getStringSet(key, null).orEmpty().toSet() }, { putStringSet(key, it) })

fun SharedPreferences.number(key: String, default: Int) =
    Setting(this, { getInt(key, default) }, { putInt(key, it) })
