package dev.miniphant.app

import android.content.Context
import android.content.Intent

/** An intent that opens the app on [session], from a notification about it. */
fun sessionIntent(context: Context, session: SessionKey): Intent =
    Intent(context, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        .putExtra(MACHINE, session.machineId)
        .putExtra(SESSION, session.sessionId)

/** The session [intent] was made for; null for an ordinary launch. */
fun requestedSession(intent: Intent): SessionKey? {
    val machine = intent.getStringExtra(MACHINE) ?: return null
    return SessionKey(machine, intent.getStringExtra(SESSION) ?: return null)
}

private const val MACHINE = "machine"
private const val SESSION = "session"
