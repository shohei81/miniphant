package dev.miniphant.app

import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Delay
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Status

private const val HOUR = 3_600_000L

class QuestionsTest {
    private val clock = Clock()
    private val key = SessionKey("m", "3")
    private val yes = Choice("Yes", null, ChoiceKind.ALLOW, listOf("1"), false)
    private val question = Question(QuestionKind.APPROVAL, "", "", "npm install", choices = listOf(yes), seen = "first")

    /** How often the machine was asked, whether it can answer, and what its session asks now. */
    private var reads = 0
    private var there = true
    private var asks = question

    private val questions = Questions(
        ask = {
            reads++
            if (!there) throw HubException.Closed("not connected")
            asks
        },
        press = { _, _, _, _ -> Answered.Pressed },
        CoroutineScope(clock),
    )

    /** The machine, on which a session waits, stands so now. */
    private fun report(status: Status) {
        val session = Session("3", "claude", "relay fixes", SessionStatus.BLOCKED, null, "~", true, null, null, null, null)
        questions.machinesChanged(listOf(MachineState("m", null, "mac", status, Machine("mac", 1u, "0.1.11", true, listOf(session)))))
    }

    @Test
    fun a_machine_that_is_away_is_not_asked_until_it_is_back() {
        there = false
        report(Status.Connected)
        clock.pass(1)
        report(Status.Retrying("connection lost", Away.SILENT))
        clock.pass(HOUR)
        assertEquals(1, reads)

        there = true
        report(Status.Connected)
        clock.pass(1)
        assertEquals(question, questions.asked.value[key]?.question)
    }

    @Test
    fun a_question_is_read_again_only_while_someone_looks() {
        report(Status.Connected)
        clock.pass(HOUR)
        assertEquals(1, reads)

        CoroutineScope(clock).launch { questions.look { awaitCancellation() } }
        clock.pass(10_000)
        assertTrue("read $reads times", reads >= 5)
    }

    @Test
    fun what_a_session_asks_after_an_answer_is_read_with_nobody_looking() {
        report(Status.Connected)
        clock.pass(HOUR)
        runBlocking { questions.answer(key, "first", yes) }
        asks = question.copy(code = "npm test", seen = "second")
        clock.pass(HOUR)
        assertEquals("second", questions.asked.value[key]?.question?.seen)
        assertEquals(2, reads)
    }

    @Test
    fun an_answer_that_changes_nothing_ends_the_reading_as_well() {
        report(Status.Connected)
        clock.pass(1_000)
        runBlocking { questions.answer(key, "first", yes) }
        clock.pass(HOUR)
        assertTrue("read $reads times", reads <= 5)
    }
}

/** A dispatcher whose time passes when the test says so. */
@OptIn(InternalCoroutinesApi::class)
private class Clock : CoroutineDispatcher(), Delay {
    private class Task(val at: Long, val run: () -> Unit)

    private val tasks = ArrayList<Task>()
    private var now = 0L

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        tasks += Task(now, block::run)
    }

    override fun scheduleResumeAfterDelay(timeMillis: Long, continuation: CancellableContinuation<Unit>) {
        tasks += Task(now + timeMillis) { continuation.resume(Unit) }
    }

    fun pass(millis: Long) {
        val end = now + millis
        while (true) {
            val next = tasks.filter { it.at <= end }.minByOrNull { it.at } ?: break
            tasks -= next
            now = next.at
            next.run()
        }
        now = end
    }
}
