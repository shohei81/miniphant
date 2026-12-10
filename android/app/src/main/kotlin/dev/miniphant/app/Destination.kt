package dev.miniphant.app

import android.content.Context
import android.content.Intent

/** A place in the app a notification can lead to. */
sealed interface Destination {
    /** Everything that waits for the user. */
    data object Inbox : Destination

    data class Session(val key: SessionKey) : Destination

    data class Chat(val bot: BotKey) : Destination

    /** The call with [bot] that is going on. */
    data class Call(val bot: BotKey) : Destination

    /** An intent that opens the app here. */
    fun intent(context: Context): Intent {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        return when (this) {
            Inbox -> intent.putExtra(KIND, INBOX)
            is Session -> intent.putExtra(KIND, SESSION).putExtra(MACHINE, key.machineId).putExtra(NAME, key.sessionId)
            is Chat -> intent.putExtra(KIND, CHAT).putExtra(MACHINE, bot.machineId).putExtra(NAME, bot.name)
            is Call -> intent.putExtra(KIND, CALL).putExtra(MACHINE, bot.machineId).putExtra(NAME, bot.name)
        }
    }

    companion object {
        private const val KIND = "destination"
        private const val MACHINE = "machine"
        private const val NAME = "name"
        private const val INBOX = "inbox"
        private const val SESSION = "session"
        private const val CHAT = "chat"
        private const val CALL = "call"

        /** The destination [intent] was made for; null for an ordinary launch. */
        fun of(intent: Intent): Destination? {
            val kind = intent.getStringExtra(KIND) ?: return null
            if (kind == INBOX) return Inbox
            val machine = intent.getStringExtra(MACHINE) ?: return null
            val name = intent.getStringExtra(NAME) ?: return null
            return when (kind) {
                CHAT -> Chat(BotKey(machine, name))
                CALL -> Call(BotKey(machine, name))
                else -> Session(SessionKey(machine, name))
            }
        }
    }
}
