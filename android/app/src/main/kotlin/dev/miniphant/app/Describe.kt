package dev.miniphant.app

import android.content.res.Resources
import androidx.annotation.StringRes
import uniffi.mphant_ffi.HubException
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

val Session.kind: SessionStatus
    get() = when (status) {
        "working" -> SessionStatus.Working
        "blocked" -> SessionStatus.Blocked
        "idle" -> SessionStatus.Idle
        "done" -> SessionStatus.Done
        else -> SessionStatus.Unknown
    }

/** True when herdr is not running next to the hub. */
val MachineState.offline: Boolean
    get() = status is Status.Connected && snapshot?.online == false

/** True when the machine shows no sessions until the user does something about it. */
val MachineState.troubled: Boolean
    get() = status is Status.Stopped || offline

fun MachineState.describeStatus(resources: Resources): String =
    when (val status = status) {
        Status.Connecting -> resources.getString(R.string.machine_connecting)
        Status.Connected ->
            resources.getString(if (offline) R.string.machine_offline else R.string.machine_connected)
        is Status.Retrying -> resources.getString(R.string.machine_retrying, status.reason)
        is Status.Stopped -> resources.getString(R.string.machine_stopped, status.reason)
    }

/** The wording of the client core's own error messages, which the bindings do not carry over. */
fun HubException.describe(resources: Resources): String =
    when (this) {
        is HubException.Unreachable -> resources.getString(R.string.error_unreachable, reason)
        is HubException.Untrusted -> resources.getString(R.string.error_untrusted, reason)
        is HubException.Rejected -> resources.getString(R.string.error_rejected)
        is HubException.Closed -> resources.getString(R.string.error_closed, reason)
        is HubException.Protocol -> resources.getString(R.string.error_protocol, reason)
        is HubException.InvalidLink -> resources.getString(R.string.error_invalid_link)
        // The hub's own explanation, e.g. "this device is paired read-only".
        is HubException.Refused -> reason
    }
