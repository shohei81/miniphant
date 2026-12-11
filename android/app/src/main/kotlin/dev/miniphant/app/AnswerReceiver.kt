package dev.miniphant.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Status

/**
 * Answers from a notification's buttons, without opening the app: Allow and
 * Deny on an approval, and the keys that answer a waiting session. The
 * answer travels over the connection [HubService] keeps up; the
 * notification goes away when the hub reports the approval gone or the
 * session no longer waiting.
 */
class AnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as MiniphantApp
        val machine = intent.getStringExtra(EXTRA_MACHINE) ?: return
        val pending = goAsync()
        app.scope.launch {
            val problem = try {
                withTimeout(ANSWER_MILLIS) {
                    // The broadcast may be what started the process; the hub
                    // refuses commands until its connection is up.
                    app.hubs.machines.first { machines ->
                        machines.find { it.id == machine }?.status.let { it == null || it is Status.Connected }
                    }
                    when (intent.action) {
                        ACTION_KEY -> app.hubs.keys(intent.session(machine), listOfNotNull(intent.getStringExtra(EXTRA_KEY)))
                        else -> app.hubs.decide(intent.approval(machine), allow = intent.action == ACTION_ALLOW)
                    }
                }
                null
            } catch (e: HubException) {
                e.message.orEmpty()
            } catch (_: TimeoutCancellationException) {
                context.getString(R.string.answer_unsent)
            }
            if (problem != null) {
                when (intent.action) {
                    ACTION_KEY -> app.notifier.unanswered(intent.session(machine), problem)
                    else -> app.notifier.undecided(intent.approval(machine), problem)
                }
            }
            pending.finish()
        }
    }

    companion object {
        private const val ACTION_ALLOW = "dev.miniphant.app.ALLOW"
        private const val ACTION_DENY = "dev.miniphant.app.DENY"
        private const val ACTION_KEY = "dev.miniphant.app.KEY"
        private const val EXTRA_MACHINE = "machine"
        private const val EXTRA_APPROVAL = "approval"
        private const val EXTRA_SESSION = "session"
        private const val EXTRA_KEY = "key"

        /** A receiver gets about ten seconds; leave room to report a failure. */
        private const val ANSWER_MILLIS = 8_000L

        private fun Intent.approval(machine: String) = ApprovalKey(machine, getLongExtra(EXTRA_APPROVAL, 0).toULong())

        private fun Intent.session(machine: String) = SessionKey(machine, getStringExtra(EXTRA_SESSION).orEmpty())

        fun decision(context: Context, approval: ApprovalKey, allow: Boolean): Intent =
            Intent(context, AnswerReceiver::class.java)
                .setAction(if (allow) ACTION_ALLOW else ACTION_DENY)
                // Extras do not tell pending intents apart; the data does.
                .setData(Uri.fromParts("approval", "${approval.machineId}/${approval.id}", null))
                .putExtra(EXTRA_MACHINE, approval.machineId)
                .putExtra(EXTRA_APPROVAL, approval.id.toLong())

        fun keys(context: Context, session: SessionKey, key: String): Intent =
            Intent(context, AnswerReceiver::class.java)
                .setAction(ACTION_KEY)
                .setData(Uri.fromParts("session", "${session.machineId}/${session.sessionId}/$key", null))
                .putExtra(EXTRA_MACHINE, session.machineId)
                .putExtra(EXTRA_SESSION, session.sessionId)
                .putExtra(EXTRA_KEY, key)
    }
}
