package dev.miniphant.app

import android.content.res.Resources
import androidx.annotation.StringRes
import dev.miniphant.app.call.CallPhase
import java.io.File
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** The states herdr reports for an agent. */
enum class SessionStatus {
    Working,

    /** The agent is waiting for the user. */
    Blocked,
    Idle,

    /** Finished, and not looked at since. */
    Done,
    Unknown,
}

/** What a session is called: its terminal's title, else the directory it works in, else where herdr has it. */
val Session.name: String
    get() = title?.takeIf { it.isNotEmpty() }
        ?: cwd?.takeIf { it.isNotEmpty() }?.let { File(it).name.ifEmpty { it } }
        ?: paneId

/** How long ago something happened, for a row's trailing slot: `now`, `4m`, `3h`, `2d`, `3w`. */
fun age(seconds: Long): String {
    val minutes = seconds.coerceAtLeast(0) / 60
    return when {
        minutes < 1 -> "now"
        minutes < 60 -> "${minutes}m"
        minutes < 24 * 60 -> "${minutes / 60}h"
        minutes < 7 * 24 * 60 -> "${minutes / (24 * 60)}d"
        else -> "${minutes / (7 * 24 * 60)}w"
    }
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

/** A blocked session's question as its card shows it: the question, then its choices a line each. */
val Question.shown: String
    get() = buildString {
        append(text)
        if (choices.isNotEmpty()) append('\n')
        for (choice in choices) append("\n${choice.key}. ${choice.label}")
    }

/** The keys a question's card offers: one for each choice, then esc; enter as well where the screen offers none. */
val Question.answerKeys: List<String>
    get() = choices.map { it.key }.ifEmpty { listOf("enter") } + "esc"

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
