package dev.miniphant.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.app.RemoteInput
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Status

/**
 * Answers a waiting session from its notification's buttons, without opening
 * the app. The hub presses the keys only if the session still asks the
 * question the notification shows. The answer travels over the connection
 * [HubService] keeps up; the notification goes away once it arrived.
 */
class AnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as MiniphantApp
        val session = SessionKey(
            intent.getStringExtra(EXTRA_MACHINE) ?: return,
            intent.getStringExtra(EXTRA_SESSION) ?: return,
        )
        if (app.habits.locks.value) {
            // From a notification older than the app's lock.
            app.notifier.unanswered(session, app.speaking.getString(R.string.answer_in_app))
            return
        }
        val seen = intent.getStringExtra(EXTRA_SEEN) ?: return
        val keys = intent.getStringArrayListExtra(EXTRA_KEYS) ?: return
        val kind = ChoiceKind.entries.find { it.name == intent.getStringExtra(EXTRA_KIND) } ?: return
        val words = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(WORDS)?.toString()
        val choice = Choice(intent.getStringExtra(EXTRA_LABEL).orEmpty(), null, kind, keys, writes = words != null)
        val pending = goAsync()
        app.scope.launch {
            val problem = try {
                withTimeout(ANSWER_MILLIS) {
                    // The broadcast may be what started the process; the hub
                    // refuses commands until its connection is up.
                    app.hubs.machines.first { machines ->
                        machines.find { it.id == session.machineId }?.status.let { it == null || it is Status.Connected }
                    }
                    app.questions.answer(session, seen, choice, words)?.let(app.speaking::getString)
                }
            } catch (e: HubException) {
                e.message.orEmpty()
            } catch (_: TimeoutCancellationException) {
                app.speaking.getString(R.string.answer_unsent)
            }
            if (problem != null) app.notifier.unanswered(session, problem) else app.notifier.answered(session)
            pending.finish()
        }
    }

    companion object {
        private const val EXTRA_MACHINE = "machine"
        private const val EXTRA_SESSION = "session"
        private const val EXTRA_SEEN = "seen"
        private const val EXTRA_KEYS = "keys"
        private const val EXTRA_KIND = "kind"
        private const val EXTRA_LABEL = "label"

        /** Where the system puts the user's own words. */
        const val WORDS = "words"

        /** A receiver gets about ten seconds; leave room to report a failure. */
        private const val ANSWER_MILLIS = 8_000L

        /** Gives [choice] in [session] if it still asks the question [seen]. */
        fun intent(context: Context, session: SessionKey, seen: String, choice: Choice): Intent =
            Intent(context, AnswerReceiver::class.java)
                // Extras do not tell pending intents apart; the data does.
                .setData(Uri.fromParts("session", "${session.machineId}/${session.sessionId}/${choice.keys.joinToString("+")}", null))
                .putExtra(EXTRA_MACHINE, session.machineId)
                .putExtra(EXTRA_SESSION, session.sessionId)
                .putExtra(EXTRA_SEEN, seen)
                .putStringArrayListExtra(EXTRA_KEYS, ArrayList(choice.keys))
                .putExtra(EXTRA_KIND, choice.kind.name)
                .putExtra(EXTRA_LABEL, choice.labelled().label)
    }
}
