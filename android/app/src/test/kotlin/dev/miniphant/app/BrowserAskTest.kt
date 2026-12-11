package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class BrowserAskTest {
    @Test
    fun a_submit_shows_the_page_the_element_and_what_was_typed() {
        val ask = browserAsk(
            "browser: Submit \"Request a quote\" on shop.example",
            "Page: https://shop.example/quote\nElement: button \"Request a quote\"\nForm:\n  Name: Ann\n  Password: •••",
        )
        assertEquals(
            BrowserAsk("https://shop.example/quote", "button \"Request a quote\"", "Name: Ann\nPassword: •••"),
            ask,
        )
    }

    @Test
    fun a_value_typed_over_lines_stays_with_its_field() {
        val ask = browserAsk(
            "browser: Submit a form on shop.example",
            "Page: https://shop.example/\nElement: button\nForm:\n  Note: one\ntwo\n  Name: Ann",
        )
        assertEquals("Note: one\ntwo\nName: Ann", ask?.form)
    }

    @Test
    fun an_ask_without_an_element_has_the_page_alone() {
        assertEquals(
            BrowserAsk("https://shop.example/", null, null),
            browserAsk("browser: Upload a file on shop.example", "Page: https://shop.example/"),
        )
    }

    @Test
    fun other_approvals_and_other_layouts_are_shown_as_they_are() {
        assertNull(browserAsk("mail: send_mail", "Page: https://shop.example/"))
        assertNull(browserAsk("browser: Click", "{\"ref\":\"e5\"}"))
        assertNull(browserAsk("browser: Click", "Page: https://shop.example/\nSomething else"))
    }
}
