package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.DoorProxy

class PagesTest {
    private fun named(text: String, files: Boolean = true) = pagesIn(text, files).map(text::substring)

    @Test
    fun an_address_is_found_wherever_an_agent_writes_it() {
        for ((text, address) in listOf(
            "  ➜  Local:   http://localhost:5173/" to "http://localhost:5173/",
            "It runs at localhost:3000." to "localhost:3000",
            "see (http://127.0.0.1:8000/a_(b)?x=1#c)!" to "http://127.0.0.1:8000/a_(b)?x=1#c",
            "**http://0.0.0.0:8080**" to "http://0.0.0.0:8080",
            "http://localhost:5173/料金" to "http://localhost:5173/",
            "http://localhost:5173で確認できます" to "http://localhost:5173",
            "listening on [::1]:4321" to "[::1]:4321",
            "http://localhost" to "http://localhost",
        )) assertEquals(text, listOf(address), named(text))
    }

    @Test
    fun what_is_not_the_machine_itself_is_no_address() {
        for (text in listOf(
            "localhost", "127.0.0.1", "http://localhost.example.com/", "https://example.com/localhost:80", "notlocalhost:80",
            "http://localhost:5173@example.com/", "http://192.168.0.7:5173/", "src/localhost.rs:12",
        )) assertEquals(text, emptyList<String>(), named(text))
    }

    @Test
    fun an_html_file_is_found_by_its_name() {
        assertEquals(listOf("out/slides.html", "./about.htm"), named("I wrote out/slides.html and ./about.htm."))
        assertEquals(listOf("slides.html"), named("slides.htmlを作りました"))
        assertEquals(emptyList<String>(), named("index.html:12, page.html.erb, https://example.com/index.html"))
        assertEquals(emptyList<String>(), named("dist/index.html  0.46 kB", files = false))
        assertEquals(listOf("http://localhost:8000/index.html"), named("http://localhost:8000/index.html"))
    }

    @Test
    fun code_is_a_page_only_as_a_whole() {
        for (text in listOf("localhost:5173", "http://localhost:5173/a", "slides/index.html", "/src/資料.html#3")) assertTrue(text, isPage(text))
        for (text in listOf("5173", "open slides.html", "curl http://localhost:5173", "https://example.com/a.html", "a.md", "")) assertFalse(text, isPage(text))
    }

    @Test
    fun only_the_machine_itself_has_an_own_port() {
        assertEquals(5173, ownPort("http://localhost:5173/a"))
        assertEquals(443, ownPort("https://127.0.0.1"))
        assertEquals(80, ownPort("http://shop.localhost?x"))
        for (url in listOf("http://localhost@example.com/", "http://localhost:80@example.com/", "http://localhost.example.com/", "ftp://localhost/", "http://10.0.0.1/")) {
            assertNull(url, ownPort(url))
        }
    }

    @Test
    fun a_file_has_its_path_for_a_name_and_not_the_port_it_is_shown_by() {
        val files = setOf(50001)
        assertEquals(PagePlace.InFile("Bild ä/a+b.html", "#/3"), placeOf("http://localhost:50001/Bild%20%C3%A4/a+b.html#/3", files))
        assertEquals(PagePlace.InFile("%zz.html"), placeOf("http://localhost:50001/%zz.html", files))
        assertEquals("localhost:3000/pricing/", placeOf("http://localhost:3000/pricing/", files)?.short)
        assertEquals("http://localhost:3000", placeOf("http://localhost:3000/", files)?.address)
        assertNull(placeOf("https://example.com/", files))
    }

    @Test
    fun a_place_comes_back_from_saved_state() {
        for (place in listOf(PagePlace.Served("https://localhost:3000/a?b|c"), PagePlace.InFile("a|b.html", "#1"), PagePlace.InFile("a.html"))) {
            assertEquals(place, PagePlace.decode(place.encode()))
        }
    }

    @Test
    fun a_page_leads_to_the_browser_only_when_it_was_touched() {
        assertEquals(Leads.Here, leads("http://localhost:3000/", whole = true, touched = false))
        assertEquals(Leads.Browser, leads("https://example.com/", whole = true, touched = true))
        assertEquals(Leads.Nowhere, leads("https://example.com/", whole = true, touched = false))
        // A frame of another site stands in the page.
        assertEquals(Leads.Here, leads("https://example.com/embed", whole = false, touched = false))
        for (own in listOf("mphant://pair/x", "intent://x#Intent;end", "file:///sdcard/a.html", "javascript:alert(1)")) {
            assertEquals(own, Leads.Nowhere, leads(own, whole = true, touched = true))
            assertEquals(own, Leads.Nowhere, leads(own, whole = false, touched = true))
        }
    }

    @Test
    fun the_password_is_for_the_proxy_alone() {
        val pass = ProxyPass(DoorProxy(40000u, realm = "Miniphant 7f3a", user = "miniphant", password = "secret"))
        assertFalse(pass.asks("localhost", "Miniphant 7f3a"))
        assertFalse(pass.asks("127.0.0.1", "Miniphant"))
        assertFalse(pass.asks("127.0.0.1", null))
        assertTrue(pass.asks("127.0.0.1", "Miniphant 7f3a"))
        // A page behind it that has learned the realm, before or after it is there.
        assertFalse(pass.asks("127.0.0.1", "Miniphant 7f3a"))
        // What was asked for the first time was given up.
        pass.loads()
        assertTrue(pass.asks("127.0.0.1", "Miniphant 7f3a"))
        pass.through()
        pass.loads()
        assertFalse(pass.asks("127.0.0.1", "Miniphant 7f3a"))
    }

    @Test
    fun a_picture_is_no_finer_than_an_agent_needs() {
        assertEquals(800 to 1600, pictureSize(1200, 2400, density = 3f))
        assertEquals(1000 to 2000, pictureSize(1600, 3200, density = 1.5f))
        assertEquals(400 to 300, pictureSize(400, 300, density = 1f))
    }

    @Test
    fun what_was_written_stays_before_the_page() {
        val address = "http://localhost:5173/"
        assertEquals("$address ", withPage("", address, ""))
        assertEquals("Make it red\n\n> one\n> two\n\n$address ", withPage("Make it red ", address, " one\ntwo\n"))
        // A second picture of the same page.
        assertEquals("$address too tall ", withPage("$address too tall", address, ""))
    }
}
