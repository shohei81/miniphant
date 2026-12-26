package dev.miniphant.app.terminal

import android.view.KeyEvent
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.miniphant.app.R

/** Ctrl and Alt of the key row: tapped, each holds for the next key. */
@Stable
class StickyKeys {
    var ctrl by mutableStateOf(false)
    var alt by mutableStateOf(false)

    val held: Boolean get() = ctrl || alt

    fun release() {
        ctrl = false
        alt = false
    }
}

/** What stands on one key of the row, and what a tap on it does. */
class Cap(
    val does: Does,
    val text: String,
    /** What a screen reader says where the text does not read. */
    @param:StringRes val spoken: Int? = null,
    @param:DrawableRes val icon: Int? = null,
) {
    sealed interface Does {
        /** Presses the key the core calls [key]; one that [repeats] goes on while it is held. */
        class Press(val key: String, val ctrl: Boolean = false, val repeats: Boolean = false) : Does

        /** Ctrl or Alt: holds for the next key. */
        data object HoldCtrl : Does

        data object HoldAlt : Does

        class Type(val text: String) : Does

        data object Paste : Does

        /** Sends a file to the machine and types where it is. */
        data object Attach : Does
    }
}

/** What the user can put into the row over the keyboard, mostly one key; [id] is how the choice is written down. */
class RowKey private constructor(val id: String, val caps: List<Cap>, @param:StringRes val label: Int? = null, val holds: Boolean = false) {
    companion object {
        private fun press(id: String, text: String, key: String = id, spoken: Int? = null, icon: Int? = null, ctrl: Boolean = false) =
            RowKey(id, listOf(Cap(Cap.Does.Press(key, ctrl), text, spoken, icon)), spoken)

        private fun arrow(key: String, spoken: Int, icon: Int) = Cap(Cap.Does.Press(key, repeats = true), "", spoken, icon)

        private fun types(text: String) = RowKey(text, listOf(Cap(Cap.Does.Type(text), text)))

        /** The row until the user chooses. */
        val usual: List<RowKey> = listOf(
            press("esc", "Esc"),
            press("tab", "Tab"),
            RowKey("ctrl", listOf(Cap(Cap.Does.HoldCtrl, "Ctrl")), holds = true),
            RowKey("alt", listOf(Cap(Cap.Does.HoldAlt, "Alt")), holds = true),
            types("/"),
            types("|"),
            RowKey(
                "up_down",
                listOf(arrow("up", R.string.key_up, R.drawable.ic_arrow_up), arrow("down", R.string.key_down, R.drawable.ic_arrow_down)),
                R.string.keys_up_down,
            ),
            RowKey("paste", listOf(Cap(Cap.Does.Paste, "", R.string.paste, R.drawable.ic_clipboard_paste)), R.string.paste),
        )

        /** Every key there is, those of the usual row first. */
        val all: List<RowKey> = usual + listOf(
            RowKey(
                "left_right",
                listOf(arrow("left", R.string.key_left, R.drawable.ic_arrow_left), arrow("right", R.string.key_right, R.drawable.ic_arrow_right)),
                R.string.keys_left_right,
            ),
            press("enter", "", spoken = R.string.key_enter, icon = R.drawable.ic_corner_down_left),
            RowKey("attach", listOf(Cap(Cap.Does.Attach, "", R.string.attach, R.drawable.ic_paperclip)), R.string.attach),
            press("shift_tab", "⇧Tab", key = "shift+tab", spoken = R.string.key_shift_tab),
        ) + listOf("-", "~", ":", "_", "*", "&", "$", "{", "}", "[", "]", "<", ">", "`", "\\", "#", "=").map(::types) + listOf(
            press("ctrl_c", "^C", key = "c", ctrl = true),
            press("ctrl_d", "^D", key = "d", ctrl = true),
            press("ctrl_r", "^R", key = "r", ctrl = true),
            press("ctrl_z", "^Z", key = "z", ctrl = true),
            press("home", "Home"),
            press("end", "End"),
            press("page_up", "PgUp", key = "pageup", spoken = R.string.key_page_up),
            press("page_down", "PgDn", key = "pagedown", spoken = R.string.key_page_down),
        )

        /** What an agent's own dialog is worked with. */
        val dialog: List<Cap> = listOf("esc", "tab", "up_down", "left_right", "enter").mapNotNull(::named).flatMap { it.caps }

        fun named(id: String): RowKey? = all.find { it.id == id }
    }
}

/** The core's name for a hardware key that types no character; null for one that does, or that is not for terminals. */
fun keyName(code: Int): String? = when (code) {
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_DPAD_CENTER -> "enter"
    KeyEvent.KEYCODE_ESCAPE -> "esc"
    KeyEvent.KEYCODE_TAB -> "tab"
    KeyEvent.KEYCODE_DEL -> "backspace"
    KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
    KeyEvent.KEYCODE_DPAD_UP -> "up"
    KeyEvent.KEYCODE_DPAD_DOWN -> "down"
    KeyEvent.KEYCODE_DPAD_LEFT -> "left"
    KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
    KeyEvent.KEYCODE_MOVE_HOME -> "home"
    KeyEvent.KEYCODE_MOVE_END -> "end"
    KeyEvent.KEYCODE_PAGE_UP -> "pageup"
    KeyEvent.KEYCODE_PAGE_DOWN -> "pagedown"
    in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "f${code - KeyEvent.KEYCODE_F1 + 1}"
    else -> null
}
