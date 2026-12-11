package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class SessionFoldersTest {
    @Test
    fun recent_folders_come_before_the_ones_sessions_work_in() {
        val folders = sessionFolders(
            recent = listOf("/src/api", "/src/web"),
            working = listOf("/src/tools", null, "/src/web/", "/src/api"),
        )
        assertEquals(listOf("/src/api", "/src/web", "/src/tools"), folders)
    }

    @Test
    fun folders_stop_at_the_limit() {
        assertEquals(listOf("/a", "/b"), sessionFolders(listOf("/a", "/b"), listOf("/c"), limit = 2))
    }

    @Test
    fun a_folder_opened_again_moves_to_the_front() {
        assertEquals(listOf("/src/web", "/src/api"), rememberingFolder("/src/web/", listOf("/src/api", "/src/web")))
        assertEquals(listOf("/"), rememberingFolder("/", listOf("/a"), limit = 1))
    }
}
