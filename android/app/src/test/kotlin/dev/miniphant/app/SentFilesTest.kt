package dev.miniphant.app

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.mphant_ffi.MessageFile

class SentFilesTest {
    @get:Rule
    val cache = TemporaryFolder()

    private val session = SessionKey("m", "3")

    private fun file(name: String) = MessageFile(name, "/tmp/$name", true, 5uL)

    @Test
    fun a_file_that_is_here_does_not_wait_for_one_being_fetched() = runBlocking {
        val fetching = CompletableDeferred<Unit>()
        val sent = SentFiles(cache.root) { _, _ ->
            fetching.complete(Unit)
            awaitCancellation()
        }
        sent.keep("m", "/tmp/here.png", "here.png", "hello".encodeToByteArray())
        val other = launch { sent.whole(session, file("large.png")) }
        fetching.await()
        assertEquals("hello", withTimeout(10_000) { sent.whole(session, file("here.png")) }?.readText())
        other.cancel()
    }

    @Test
    fun a_file_that_two_tiles_show_is_fetched_once() = runBlocking {
        val fetched = ArrayList<String>()
        val sent = SentFiles(cache.root) { _, path ->
            fetched += path
            "hello".encodeToByteArray()
        }
        val both = List(2) { async { sent.whole(session, file("a.png")) } }.awaitAll()
        assertEquals(listOf("hello", "hello"), both.map { it?.readText() })
        assertEquals(listOf("/tmp/a.png"), fetched)
    }
}
