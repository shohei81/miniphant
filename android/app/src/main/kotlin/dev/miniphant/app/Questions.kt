package dev.miniphant.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind
import uniffi.mphant_ffi.SessionStatus

/** How often what a waiting session asks is read again while someone looks. */
private const val POLL_MILLIS = 2_000L

/** How long after an answer the terminal is read again, which may first have to draw what comes next. */
private const val REDRAWN_MILLIS = 1_000L

/** How long the terminal may take to show that an answer arrived; until then its question is not asked again. */
private const val SETTLE_MILLIS = 4_000L

/** What a session asks, as last read from its terminal. */
data class Asked(
    val question: Question?,
    /** Said beside it: that it changed or went away under the user's answer. */
    val note: Int? = null,
)

/** What the user answered here, for the line that stands where the card was. */
data class Answer(
    val kind: ChoiceKind,
    val label: String,
    /** The first line of the command or change it was about. */
    val about: String?,
    /** It allowed or refused something, rather than chose. */
    val approval: Boolean,
    /** In seconds since the Unix epoch, as messages have it. */
    val at: Long,
)

/** How many answers of a session are remembered. */
private const val ANSWERS_KEPT = 50

/**
 * What the waiting sessions ask, in one place for the cards on Home, in the
 * session and in the notification: each is read when its session starts
 * waiting, after each answer given here, and again and again while a screen
 * shows it. The hub says only that a session waits, not that it asks
 * something else now.
 */
class Questions(
    private val ask: suspend (SessionKey) -> Question?,
    private val press: suspend (session: SessionKey, seen: String, keys: List<String>, text: String?) -> Answered,
    private val scope: CoroutineScope,
) {
    private val open = MutableStateFlow(emptyMap<SessionKey, Asked>())
    private val given = MutableStateFlow(emptyMap<SessionKey, List<Answer>>())
    private val lookers = MutableStateFlow(0)

    /** The machines that can be asked now, by id. A session that waits is kept while its machine is away. */
    private val connected = MutableStateFlow(emptySet<String>())
    private val readers = HashMap<SessionKey, Job>()

    /** The question of every waiting session, once it was read; without one when it cannot be. */
    val asked: StateFlow<Map<SessionKey, Asked>> = open.asStateFlow()

    /** The answers given here to each session since the app started, the latest last. */
    val answered: StateFlow<Map<SessionKey, List<Answer>>> = given.asStateFlow()

    /** The question each session was just answered, by [Question.seen], while its terminal may still show it. */
    private val settling = HashMap<SessionKey, String>()

    @Synchronized
    fun machinesChanged(machines: List<MachineState>) {
        connected.value = machines.filter { it.connected }.mapTo(HashSet()) { it.id }
        val now = HashMap<SessionKey, SessionStatus>()
        for (machine in machines) for (session in machine.sessions) now[SessionKey(machine.id, session.id)] = session.status
        for (key in readers.keys.toList()) {
            if (now[key] != SessionStatus.BLOCKED) {
                readers.remove(key)?.cancel()
                settling -= key
                open.update { it - key }
            }
        }
        for ((key, status) in now) {
            if (status == SessionStatus.BLOCKED && key !in readers) readers[key] = scope.launch { follow(key) }
        }
    }

    /** Runs [shown] while a screen shows questions, which are then kept current. */
    suspend fun look(shown: suspend () -> Unit) {
        lookers.update { it + 1 }
        try {
            shown()
        } finally {
            lookers.update { it - 1 }
        }
    }

    private suspend fun follow(key: SessionKey) {
        while (true) {
            connected.first { key.machineId in it }
            try {
                read(key, ask(key))
            } catch (_: HubException) {
                // Read again shortly; an answer is checked on the hub anyway.
            }
            delay(POLL_MILLIS)
            if (key in open.value) lookers.first { it > 0 }
        }
    }

    @Synchronized
    private fun read(key: SessionKey, question: Question?) {
        if (key !in readers) return
        if (question != null && question.seen == settling[key]) return
        val before = open.value[key]
        if (before != null && before.question == question) return
        open.update { it + (key to Asked(question)) }
    }

    /**
     * Gives [choice] as the answer to [question], with the user's own words
     * where it takes some. Null when it was pressed; else what to tell the
     * user, whose question is another one by now.
     */
    @Throws(HubException::class)
    suspend fun answer(key: SessionKey, question: String, choice: Choice, text: String? = null): Int? {
        val about = open.value[key]?.question?.takeIf { it.seen == question }
        val at = System.currentTimeMillis() / 1000
        return when (val answer = press(key, question, choice.keys, text)) {
            is Answered.Pressed -> {
                val line = about?.code?.trim()?.lineSequence()?.firstOrNull()?.ifEmpty { null }
                val approval = about?.kind == QuestionKind.APPROVAL || choice.kind != ChoiceKind.PICK
                val said = text?.ifBlank { null } ?: choice.labelled().label
                pressed(key, question, Answer(choice.kind, said, line, approval, at))
                null
            }
            is Answered.Changed -> {
                val note = if (answer.question == null) R.string.question_gone else R.string.question_changed
                open.update { it + (key to Asked(answer.question, note)) }
                note
            }
        }
    }

    @Synchronized
    private fun pressed(key: SessionKey, question: String, answer: Answer) {
        given.update { it + (key to (it[key].orEmpty() + answer).takeLast(ANSWERS_KEPT)) }
        open.update { it - key }
        settling[key] = question
        // It may ask the next thing without a pause, which is read whether or not someone looks.
        readers[key]?.let { before ->
            before.cancel()
            readers[key] = scope.launch {
                delay(REDRAWN_MILLIS)
                follow(key)
            }
        }
        scope.launch {
            delay(SETTLE_MILLIS)
            synchronized(this@Questions) { settling.remove(key, question) }
        }
    }
}

/**
 * The choices in the order the cards show them: what allows once first, then
 * what allows more, then other answers, and the refusal last. The agent's
 * order stands within each; a plain question keeps it whole.
 */
val Question.ordered: List<Choice>
    get() = choices.sortedBy {
        when (it.kind) {
            ChoiceKind.ALLOW -> 0
            ChoiceKind.ALLOW_MORE -> 1
            ChoiceKind.PICK -> 2
            ChoiceKind.DENY -> 3
        }
    }

/**
 * What the agent says about it, beside what the heading has: a question's
 * lines after its first; of an approval all but the agent's own `Do you want
 * to proceed?`, for which the heading stands.
 */
val Question.said: String
    get() {
        val lines = text.trim().lines()
        if (kind == QuestionKind.QUESTION) return lines.drop(1).joinToString("\n").trim()
        val asks = lines.last().trimEnd().let { it.endsWith('?') || it.endsWith('？') }
        // Without a command it may be all that says what is to be allowed.
        if (!asks || code == null && lines.size == 1) return lines.joinToString("\n")
        return lines.dropLast(1).joinToString("\n").trim()
    }

/** The tag agents put behind the answer they would give. */
private val recommendation = Regex("\\s*[(（](?:Recommended|推奨|おすすめ)[)）]\\s*$", RegexOption.IGNORE_CASE)

/** A choice's label and explanation without the agent's `(Recommended)`, and whether it was there. */
class Labelled(val label: String, val detail: String?, val recommended: Boolean)

fun Choice.labelled(): Labelled {
    val plain = label.replace(recommendation, "")
    val explained = detail?.replace(recommendation, "")
    return Labelled(plain, explained?.ifBlank { null }, plain != label || explained != detail)
}

/** Whether [code] is a change to a file rather than a command. */
fun isPatch(code: String): Boolean =
    code.lineSequence().any { it.startsWith("@@ ") || it.startsWith("--- ") || it.startsWith("+++ ") || it.startsWith("diff --git ") } ||
        code.lines().filter { it.isNotBlank() }.let { lines -> lines.size > 1 && lines.all { numbered.containsMatchIn(it) } }

/** A line as agents print changes: its number, then its sign or a blank. */
private val numbered = Regex("^\\s*\\d+ [ +−-]")
