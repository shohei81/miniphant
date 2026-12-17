package dev.miniphant.app.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class BackStackTest {
    /** The stack after [screen] leaves, as the app trims it. */
    private fun List<String>.leaving(screen: String) = take(keptWhenLeaving(this, screen))

    @Test
    fun backClosesTheScreenShownAndThoseAboveIt() {
        assertEquals(listOf("home"), listOf("home", "session").leaving("session"))
        assertEquals(listOf("home"), listOf("home", "session", "pane").leaving("session"))
    }

    @Test
    fun twoBacksInOneFrameCloseOneScreenAndKeepHome() {
        // New session, then a claude session opened from it, then Back twice
        // before the app has drawn again (#91): both Backs belong to the session.
        val opened = listOf("home", "new-session").leaving("new-session") + "session"
        val once = opened.leaving("session")
        assertEquals(listOf("home"), once)
        assertEquals(listOf("home"), once.leaving("session"))
    }

    @Test
    fun backAtTheRootLeavesTheStackToTheSystem() {
        assertEquals(1, keptWhenLeaving(listOf("home"), "home"))
    }

    @Test
    fun aFormClosedBeforeItsSessionOpenedTakesNothingWithIt() {
        assertEquals(listOf("home", "session"), listOf("home", "session").leaving("new-session"))
    }

    @Test
    fun aRestoredStackStartsAtHome() {
        assertEquals(listOf("home", "session"), rooted(listOf("session"), "home"))
        assertEquals(listOf("home"), rooted(emptyList(), "home"))
        assertEquals(listOf("home", "bot"), rooted(listOf("home", "bot"), "home"))
    }
}
