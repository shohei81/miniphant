package dev.miniphant.app

import android.content.res.Resources
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.format.TextStyle as JavaTextStyle
import java.time.temporal.ChronoUnit
import java.util.Locale
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind
import uniffi.mphant_ffi.Route
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Status

/** What people call an agent the hub names `claude`; the hub's own word for one this app does not know. */
fun agentName(agent: String): String = when (agent) {
    "claude" -> "Claude Code"
    "codex" -> "Codex"
    "gemini" -> "Gemini CLI"
    "grok" -> "Grok"
    "opencode" -> "OpenCode"
    "omp" -> "omp"
    "pi" -> "pi"
    "agy" -> "Antigravity"
    "copilot" -> "GitHub Copilot"
    "cursor" -> "Cursor"
    "amp" -> "Amp"
    else -> agent
}

/** What runs in the session: its agent, or a shell. */
fun Session.runs(resources: Resources): String = agent?.let(::agentName) ?: resources.getString(R.string.shell)

/** Where the session works: its repository and branch, else its folder; null when the hub cannot tell. */
val Session.place: String?
    get() = repo?.let { repo -> listOfNotNull(repo, branch).joinToString(" · ") } ?: cwd?.takeIf { it.isNotEmpty() }?.let(::folderName)

/** The last part of a path, and the path itself for `/` and `~`. */
fun folderName(path: String): String = path.trimEnd('/').substringAfterLast('/').ifEmpty { path }

/** An age in the largest whole unit, for a row's trailing slot. */
enum class AgeUnit { Now, Minutes, Hours, Days, Weeks }

/** How long ago something happened: how many of which unit. */
fun age(seconds: Long): Pair<AgeUnit, Int> {
    val minutes = seconds.coerceAtLeast(0) / 60
    return when {
        minutes < 1 -> AgeUnit.Now to 0
        minutes < 60 -> AgeUnit.Minutes to minutes.toInt()
        minutes < 24 * 60 -> AgeUnit.Hours to (minutes / 60).toInt()
        minutes < 7 * 24 * 60 -> AgeUnit.Days to (minutes / (24 * 60)).toInt()
        else -> AgeUnit.Weeks to (minutes / (7 * 24 * 60)).toInt()
    }
}

/** `now`, `4m`, `3h`, `2d`, `3w`. */
fun Resources.age(seconds: Long): String {
    val (unit, count) = dev.miniphant.app.age(seconds)
    return when (unit) {
        AgeUnit.Now -> getString(R.string.age_now)
        AgeUnit.Minutes -> getString(R.string.age_minutes, count)
        AgeUnit.Hours -> getString(R.string.age_hours, count)
        AgeUnit.Days -> getString(R.string.age_days, count)
        AgeUnit.Weeks -> getString(R.string.age_weeks, count)
    }
}

/** What an approval asks in plain words, by what it is about; for a question its first line. */
fun Question.heading(resources: Resources): String = when (kind) {
    QuestionKind.APPROVAL -> resources.getString(
        when {
            code == null -> R.string.approve_other
            isPatch(code.orEmpty()) -> R.string.approve_change
            else -> R.string.approve_command
        },
    )
    QuestionKind.QUESTION -> text.trim().lineSequence().first().ifEmpty { title ?: resources.getString(R.string.waiting_for_answer) }
}

/** How much of a command or an answer is said by itself: who wants the rest goes to it. */
private const val SAID_LENGTH = 100

/** The first line of [text], as much as one listens to without having asked for it. */
fun inShort(text: String): String {
    val line = text.trim().lineSequence().first()
    return if (line.length <= SAID_LENGTH) line else line.take(SAID_LENGTH).trimEnd() + "…"
}

/** What is asked, for a screen reader to say when it comes. */
fun Question.spoken(resources: Resources): String =
    listOfNotNull(heading(resources), code?.takeIf { it.isNotBlank() && !isPatch(it) }?.let(::inShort)).joinToString(" ")

/** What became of a question, in a word or two. */
fun Answer.said(resources: Resources): String = when (kind) {
    ChoiceKind.ALLOW -> resources.getString(R.string.answered_allowed)
    ChoiceKind.ALLOW_MORE -> resources.getString(R.string.answered_allowed_more)
    ChoiceKind.DENY -> resources.getString(R.string.answered_refused)
    ChoiceKind.PICK -> label
}

/** What was answered, and to what, for a screen reader. */
fun Answer.spoken(resources: Resources): String = listOfNotNull(said(resources), about?.let(::inShort)).joinToString(" · ")

/** What stands under the [heading]: what the agent says about it, then the command or change. */
val Question.body: String
    get() = listOfNotNull(said, code?.trim('\n')).filter { it.isNotEmpty() }.joinToString("\n")

/** Which sessions Home lists. */
enum class SessionFilter {
    All,
    Waiting,
    Working,
    Finished,
    ;

    fun takes(session: Session): Boolean = when (this) {
        All -> true
        Waiting -> session.status == SessionStatus.BLOCKED
        Working -> session.status == SessionStatus.WORKING
        Finished -> session.status == SessionStatus.DONE
    }
}

/** Whether every word of [query] is in the session's name, agent, title, folder, repository or branch. */
fun Session.matches(query: String): Boolean =
    hasWords(query, listOfNotNull(name, agent, agent?.let(::agentName), title, cwd, repo, branch))

/** Whether each word of [query] is in one of [texts]. */
internal fun hasWords(query: String, texts: List<String>): Boolean =
    query.split(' ', '　').filter { it.isNotEmpty() }.all { word -> texts.any { it.contains(word, ignoreCase = true) } }

/** What the ongoing notification counts: the sessions, those that wait for the user, the machines and those connected. */
data class Standing(val sessions: Int, val waiting: Int, val machines: Int, val connected: Int)

val List<MachineState>.standing: Standing
    get() = Standing(
        sessions = sumOf { it.sessions.size },
        waiting = sumOf { machine -> machine.sessions.count { it.status == SessionStatus.BLOCKED } },
        machines = size,
        connected = count { it.status is Status.Connected },
    )

/** The machine's state in a few words, for its card. That it may be asleep is a guess for when it has been [silent] for a while. */
fun MachineState.state(resources: Resources, silent: Boolean = true): String {
    if (!on) return resources.getString(R.string.machine_off)
    if (pairAgain) return resources.getString(R.string.machine_pair_again)
    val since = awaySince
    return when (status) {
        Status.Connecting -> resources.getString(R.string.machine_connecting)
        Status.Connected -> resources.getString(R.string.machine_connected)
        is Status.Retrying -> {
            val time = since?.let { since(it, System.currentTimeMillis(), resources.language) }
            when {
                silence == Silence.Offline -> resources.getString(R.string.away_offline)
                silence == Silence.NotAllowed -> resources.getString(R.string.away_not_allowed)
                silence == Silence.TailscaleOff -> resources.getString(R.string.away_tailscale_off)
                time == null -> resources.getString(R.string.machine_unreachable)
                silence == Silence.Asleep && silent -> resources.getString(R.string.away_since_asleep, time)
                silence == Silence.HomeOnly -> resources.getString(R.string.away_since_home, time)
                else -> resources.getString(R.string.machine_unreachable_since, time)
            }
        }
        Status.Outdated -> resources.getString(R.string.machine_old)
        Status.Rejected -> resources.getString(R.string.machine_pair_again)
        is Status.Untrusted -> resources.getString(R.string.machine_certificate)
        Status.HubStopped -> resources.getString(R.string.machine_hub_stopped)
        is Status.HostKeyChanged -> resources.getString(R.string.host_key_changed_title)
        Status.SignInRefused -> resources.getString(R.string.machine_refused)
        // Only computers sign in with the system's own ssh.
        is Status.NeedsPerson, Status.HostRefused -> resources.getString(R.string.machine_unreachable)
    }
}

/** A moment as people name it: its time today, its weekday this week, else its date. */
fun since(at: Long, now: Long, locale: Locale, zone: ZoneId = ZoneId.systemDefault()): String {
    val then = Instant.ofEpochMilli(at).atZone(zone)
    val days = ChronoUnit.DAYS.between(then.toLocalDate(), Instant.ofEpochMilli(now).atZone(zone).toLocalDate())
    return when {
        days < 1 -> DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale).format(then)
        days < 7 -> then.dayOfWeek.getDisplayName(JavaTextStyle.FULL, locale)
        else -> DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale).format(then)
    }
}

/** This phone goes on trying to reach it by itself. */
val MachineState.reconnects: Boolean get() = active && (status is Status.Connecting || status is Status.Retrying)

/** The machine's state in a sentence that says what is to be done, and why. */
fun MachineState.describeStatus(resources: Resources): String {
    if (!on) return state(resources)
    if (pairAgain) return resources.getString(R.string.machine_pair_again_hint)
    return when (val status = status) {
        Status.Connecting -> resources.getString(R.string.machine_connecting)
        Status.Connected -> state(resources)
        is Status.Retrying -> resources.getString(
            when (status.trouble) {
                Away.SILENT -> R.string.machine_silent
                Away.NO_HUB -> R.string.machine_no_hub
                Away.FORWARDING_OFF -> R.string.machine_forwarding_off
                Away.HUNG_UP -> R.string.machine_hung_up
                Away.OTHER -> R.string.machine_unreachable
            },
        )
        Status.Outdated -> resources.getString(R.string.machine_outdated)
        Status.Rejected -> resources.getString(R.string.machine_rejected)
        is Status.Untrusted -> resources.getString(R.string.machine_untrusted)
        Status.HubStopped -> resources.getString(R.string.machine_hub_stopped_hint)
        is Status.HostKeyChanged -> resources.getString(R.string.host_key_changed_body, ssh.orEmpty().substringAfter('@'))
        Status.SignInRefused -> resources.getString(R.string.ssh_refused, ssh.orEmpty().substringAfter('@'))
        is Status.NeedsPerson, Status.HostRefused -> state(resources)
    }
}

/** How the machine is reached now, in a word or two; null while it is not. */
fun MachineState.reached(resources: Resources): String? {
    if (demo) return resources.getString(R.string.route_demo)
    if (ssh != null) return resources.getString(R.string.route_ssh)
    return route?.let { reachedBy(it, resources) }
}

fun reachedBy(route: Route, resources: Resources): String = resources.getString(
    when (route) {
        Route.Ssh -> R.string.route_ssh
        Route.Local -> R.string.route_same_network
        is Route.Peer -> if (route.tailscale) R.string.route_tailscale else R.string.route_same_network
    },
)

/** Six digits as two groups of three, which are easier to compare. */
fun grouped(number: String): String = number.chunked(3).joinToString(" ")

/** `iPhone, iPad and mini`. */
fun Resources.listed(names: List<String>): String {
    if (names.size < 2) return names.firstOrNull().orEmpty()
    return names.dropLast(1).joinToString(getString(R.string.list_comma)) + getString(R.string.list_and) + names.last()
}
