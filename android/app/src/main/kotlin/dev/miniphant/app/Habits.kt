package dev.miniphant.app

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import android.content.res.Resources
import dev.miniphant.app.terminal.RowKey
import java.util.UUID
import org.json.JSONArray

/** How the user starts sessions, works in them and hears about them on this phone. */
class Habits(context: Context) {
    private val stored: SharedPreferences = context.getSharedPreferences("habits", Context.MODE_PRIVATE)

    // ---- agents

    /** Where a new session starts; null for where the last one did. */
    val folder = stored.text("default-folder")

    /** What was started before, for the next session to begin with. */
    val starts = Setting(stored, { getString(STARTS, null)?.let(Starts::decode) ?: Starts() }, { putString(STARTS, it.encode()) })

    /** Whether agents started here open their text field in Vim mode. */
    val vim = stored.flag("vim", true)

    /** The prompts the user keeps at hand; null while they are the app's own, which speak the app's language. */
    val quickPrompts = Setting<List<QuickPrompt>?>(
        stored,
        { getString(PROMPTS, null)?.let(::decodePrompts) },
        { putString(PROMPTS, JSONArray(it.orEmpty().map { prompt -> JSONArray(listOf(prompt.name, prompt.text)) }).toString()) },
    )

    // ---- conversation

    /** Whether steps that are done stand open instead of folded into one line. */
    val stepsOpen = stored.flag("steps-open", false)

    /** Whether Return on the keyboard sends instead of starting a line. */
    val returnSends = stored.flag("return-sends", false)

    // ---- terminal

    /** The shells opened here, by the session each stands beside. */
    val shells = Setting(
        stored,
        { getString(SHELLS, null)?.let(::decodeShells).orEmpty() },
        { putString(SHELLS, JSONArray(it.map { (session, shell) -> JSONArray(listOf(session.machineId, session.sessionId, shell)) }).toString()) },
    )

    /** Whether terminals take this phone's size while they are on screen. */
    val fits = stored.flag("fit", true)

    /** The size of text in terminals that take this phone's size, in points. */
    val terminalText = Setting(stored, { getFloat(TEXT, USUAL_TERMINAL_TEXT) }, { putFloat(TEXT, it) })

    /** The keys over the keyboard, in the order they stand. */
    val rowKeys = Setting(
        stored,
        { list(KEYS)?.mapNotNull(RowKey::named) ?: RowKey.usual },
        { putString(KEYS, JSONArray(it.map(RowKey::id)).toString()) },
    )

    /** Whether the screen stays on while a terminal is on it. */
    val keepsScreenOn = stored.flag("keep-screen-on", false)

    // ---- notifications and security

    val tellsWaiting = stored.flag("tell-waiting", true)
    val tellsFinished = stored.flag("tell-finished", true)
    val tellsNotices = stored.flag("tell-notices", true)

    /** The machines nothing is told about, by their ids on this phone. */
    val silentMachines = stored.names("silent-machines")

    /** Whether the user ever swiped the notification of the connection away, and was then offered to hide it for good. */
    val connectionSwiped = stored.flag("connection-swiped", false)
    val hidingOffered = stored.flag("hiding-offered", false)

    /** Whether notifications say only that there is something. */
    val hidesContent = stored.flag("hide-content", false)

    /** Whether opening the app asks who is holding the phone. */
    val locks = stored.flag("lock", false)

    // ---- this app

    /** Whether the app takes the version of its machines by itself. */
    val updatesAlone = stored.flag("update-alone", true)

    /** The version the user asked for, until it is there. */
    val updateAsked = stored.text("update-asked")

    /** The version that was turned down when it came by itself, or could not come without a question. */
    val updateRefused = stored.text("update-refused")

    // ---- machines over SSH

    /** `user@host:port` of the last machine asked for over SSH, to begin the next form with. */
    val lastSsh = stored.text("last-ssh")

    /** Four characters that tell this phone from another of the same name. */
    val mark: String by lazy {
        stored.getString(MARK, null) ?: UUID.randomUUID().toString().take(4).also { stored.edit { putString(MARK, it) } }
    }

    private companion object {
        const val MARK = "device"
        const val STARTS = "starts"
        const val PROMPTS = "quick-prompts"
        const val TEXT = "terminal-points"
        const val KEYS = "row-keys"
        const val SHELLS = "shells"

        fun SharedPreferences.list(key: String): List<String>? =
            getString(key, null)?.let { JSONArray(it) }?.let { saved -> List(saved.length(), saved::getString) }

        fun decodeShells(json: String): Map<SessionKey, String> {
            val saved = JSONArray(json)
            return List(saved.length(), saved::getJSONArray).associate { SessionKey(it.getString(0), it.getString(1)) to it.getString(2) }
        }

        fun decodePrompts(json: String): List<QuickPrompt> {
            val saved = JSONArray(json)
            return List(saved.length()) { saved.getJSONArray(it).let { pair -> QuickPrompt(pair.getString(0), pair.getString(1)) } }
        }
    }
}

/** Something the user asks often: what it is called, and what goes to the agent. */
data class QuickPrompt(val name: String, val text: String)

/** The app's own quick prompts, until the user edits them. */
fun defaultQuickPrompts(resources: Resources): List<QuickPrompt> = listOf(
    R.string.quick_prompt_1 to R.string.quick_prompt_1_text,
    R.string.quick_prompt_2 to R.string.quick_prompt_2_text,
    R.string.quick_prompt_3 to R.string.quick_prompt_3_text,
    R.string.quick_prompt_4 to R.string.quick_prompt_4_text,
).map { (name, text) -> QuickPrompt(resources.getString(name), resources.getString(text)) }

/** The text of terminals in points: what can be chosen, and what is usual. */
val terminalPoints = 8f..20f
const val USUAL_TERMINAL_TEXT = 12f
