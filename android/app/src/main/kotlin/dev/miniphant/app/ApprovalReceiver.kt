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
 * Answers an approval from the Allow and Deny buttons of its notification,
 * without opening the app. The answer travels over the connection that
 * [HubService] keeps alive; the notification goes away when the hub reports
 * the approval gone.
 */
class ApprovalReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as MiniphantApp
        val machine = intent.getStringExtra(EXTRA_MACHINE) ?: return
        val key = ApprovalKey(machine, intent.getLongExtra(EXTRA_APPROVAL, 0).toULong())
        val allow = intent.action == ACTION_ALLOW
        val pending = goAsync()
        app.scope.launch {
            try {
                withTimeout(ANSWER_MILLIS) {
                    // The broadcast may be what started the process; the hub
                    // refuses commands until its connection is up.
                    app.hubs.machines.first { machines ->
                        machines.find { it.id == machine }?.status.let { it == null || it is Status.Connected }
                    }
                    app.hubs.decide(key, allow)
                }
            } catch (e: HubException) {
                app.notifier.undecided(key, e.message.orEmpty())
            } catch (_: TimeoutCancellationException) {
                app.notifier.undecided(key, context.getString(R.string.approval_unsent))
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private const val ACTION_ALLOW = "dev.miniphant.app.ALLOW"
        private const val ACTION_DENY = "dev.miniphant.app.DENY"
        private const val EXTRA_MACHINE = "machine"
        private const val EXTRA_APPROVAL = "approval"

        /** A receiver gets about ten seconds; leave room to report a failure. */
        private const val ANSWER_MILLIS = 8_000L

        fun intent(context: Context, approval: ApprovalKey, allow: Boolean): Intent =
            Intent(context, ApprovalReceiver::class.java)
                .setAction(if (allow) ACTION_ALLOW else ACTION_DENY)
                // Extras do not tell pending intents apart; the data does.
                .setData(Uri.fromParts("approval", "${approval.machineId}/${approval.id}", null))
                .putExtra(EXTRA_MACHINE, approval.machineId)
                .putExtra(EXTRA_APPROVAL, approval.id.toLong())
    }
}
