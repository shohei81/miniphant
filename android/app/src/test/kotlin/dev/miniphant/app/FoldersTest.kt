package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.mphant_ffi.KnownFolder

class FoldersTest {
    private val folders = listOf("/home/me/notes", "/home/me/mini/docs", "/home/me/src/miniphant", "/srv/m-i-n-i").map { KnownFolder(it, null) }

    @Test
    fun a_search_puts_folders_named_like_it_first() {
        assertEquals(
            listOf("/home/me/src/miniphant", "/home/me/mini/docs", "/srv/m-i-n-i"),
            foldersFor("mini", folders).map { it.path },
        )
        assertEquals(folders, foldersFor(" ", folders))
    }

    @Test
    fun a_path_is_told_from_a_search() {
        assertEquals("/tmp", typedPath("/tmp/"))
        assertEquals("/", typedPath("/"))
        assertEquals("~/src", typedPath(" ~/src/ "))
        assertNull(typedPath("~x"))
        assertNull(typedPath("src/mini"))
    }

    @Test
    fun paths_are_written_below_home_and_walked_up() {
        assertEquals("~/src", shortPath("/home/me/src", "/home/me"))
        assertEquals("/home/meta", shortPath("/home/meta", "/home/me"))
        assertEquals("/", parentFolder("/home"))
        assertNull(parentFolder("/"))
    }
}
