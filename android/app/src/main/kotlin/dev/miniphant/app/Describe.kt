package dev.miniphant.app

import android.content.res.Resources
import androidx.annotation.StringRes
import dev.miniphant.app.call.CallPhase
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** The states herdr reports for an agent. */
enum class SessionStatus(@param:StringRes val label: Int) {
    Working(R.string.status_working),

    /** The agent is waiting for the user. */
    Blocked(R.string.status_blocked),
    Idle(R.string.status_idle),
    Done(R.string.status_done),
    Unknown(R.string.status_unknown),
}

val CallPhase.label: Int
    @StringRes get() = when (this) {
        CallPhase.Connecting -> R.string.call_connecting
        CallPhase.Listening -> R.string.call_listening
        CallPhase.Speaking -> R.string.call_speaking
        CallPhase.Working -> R.string.call_working
        CallPhase.Muted -> R.string.call_muted
        CallPhase.Paused -> R.string.call_paused
        CallPhase.Ended -> R.string.call_ended
    }

val Session.kind: SessionStatus
    get() = when (status) {
        "working" -> SessionStatus.Working
        "blocked" -> SessionStatus.Blocked
        "idle" -> SessionStatus.Idle
        "done" -> SessionStatus.Done
        else -> SessionStatus.Unknown
    }

/** The sessions on this machine whose agent waits for the user. */
val MachineState.blocked: List<Session>
    get() = sessions.filter { it.kind == SessionStatus.Blocked }

/** How many things wait for the user on these machines: agents with a question, and approvals. */
val List<MachineState>.waiting: Int
    get() = sumOf { it.blocked.size + it.approvals.size }

/** True when herdr is not running next to the hub. */
val MachineState.offline: Boolean
    get() = status is Status.Connected && snapshot?.online == false

/** True when the machine shows nothing until the user does something about it. */
val MachineState.troubled: Boolean
    get() = status is Status.Rejected || status is Status.Untrusted || offline

fun MachineState.describeStatus(resources: Resources): String =
    when (val status = status) {
        Status.Connecting -> resources.getString(R.string.machine_connecting)
        Status.Connected ->
            resources.getString(if (offline) R.string.machine_offline else R.string.machine_connected)
        is Status.Retrying -> resources.getString(R.string.machine_retrying, status.reason)
        Status.Rejected -> resources.getString(R.string.machine_rejected)
        is Status.Untrusted -> resources.getString(R.string.machine_untrusted)
    }
