package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

class SwitchesTest {
    private val all = listOf("inbox", "notes", "travel")

    @Test
    fun turning_one_off_from_every_one_keeps_the_rest() {
        assertEquals(listOf("inbox", "travel"), chosenAfter(null, all, "notes", on = false))
    }

    @Test
    fun switches_add_and_remove_from_the_chosen_list() {
        assertEquals(listOf("inbox", "notes"), chosenAfter(listOf("inbox"), all, "notes", on = true))
        assertEquals(listOf("inbox"), chosenAfter(listOf("inbox"), all, "inbox", on = true))
        assertEquals(emptyList<String>(), chosenAfter(listOf("inbox"), all, "inbox", on = false))
    }

    @Test
    fun the_every_one_switch_chooses_null_or_what_there_is_now() {
        assertNull(everyOne(true, all))
        assertEquals(all, everyOne(false, all))
    }

    @Test
    fun a_flipped_switch_moves_before_the_hub_answers() {
        val hub = listOf("inbox")
        val flipped = Switches().one("notes", true, hub, all)
        assertEquals(Flip(1, listOf("inbox", "notes")), flipped.flip)
        assertEquals(listOf("inbox", "notes"), flipped.switches.shown(hub))

        val every = Switches().every(false, null, all)
        assertEquals(Flip(1, all), every.flip)
        assertEquals(all, every.switches.shown(null))
        assertNull(every.switches.every(true, null, all).switches.shown(null))
    }

    @Test
    fun a_flip_that_changes_nothing_sends_nothing() {
        val hub = listOf("inbox")
        val switches = Switches()
        val flipped = switches.one("inbox", true, hub, all)
        assertNull(flipped.flip)
        assertSame(switches, flipped.switches)
        assertNull(switches.every(true, null, all).flip)
    }

    @Test
    fun a_refused_flip_goes_back_to_the_hubs_choice() {
        val hub = listOf("inbox")
        val flipped = Switches().one("inbox", false, hub, all)
        assertEquals(emptyList<String>(), flipped.switches.shown(hub))
        assertEquals(hub, flipped.switches.refused(1, hub).shown(hub))

        val every = Switches().every(true, hub, all)
        assertEquals(hub, every.switches.refused(1, hub).shown(hub))
    }

    @Test
    fun the_flip_stays_until_the_hubs_list_says_so_then_the_hub_has_the_last_word() {
        val flipped = Switches().one("travel", true, listOf("inbox"), all)
        // Answered before the list of bots changed: the old list is not shown again.
        val answered = flipped.switches.answered(listOf("inbox"))
        assertEquals(listOf("inbox", "travel"), answered.shown(listOf("inbox")))
        // The hub keeps it sorted; the switches follow whatever it says from then on.
        val heard = answered.heard()
        assertEquals(listOf("inbox", "travel"), heard.shown(listOf("inbox", "travel")))
        assertEquals(listOf("notes"), heard.shown(listOf("notes")))
    }

    @Test
    fun a_list_that_already_says_so_when_answered_settles_the_flip() {
        val flipped = Switches().one("inbox", true, listOf("travel"), all)
        // The list of bots came first, sorted: [inbox, travel] for [travel, inbox].
        val answered = flipped.switches.heard().answered(listOf("inbox", "travel"))
        assertEquals(listOf("notes"), answered.shown(listOf("notes")))
    }

    @Test
    fun another_devices_choice_wins_once_every_flip_is_answered() {
        val hub = listOf("inbox")
        val answered = Switches().one("notes", true, hub, all).switches.answered(hub)
        assertEquals(listOf("travel"), answered.heard().shown(listOf("travel")))
    }

    @Test
    fun a_quick_second_flip_builds_on_the_first_and_decides() {
        val hub = listOf("inbox")
        val first = Switches().one("notes", true, hub, all)
        val second = first.switches.one("travel", true, hub, all)
        assertEquals(Flip(2, listOf("inbox", "notes", "travel")), second.flip)
        // The hub's word on the first flip does not undo the second.
        val firstDone = second.switches.heard().answered(listOf("inbox", "notes"))
        assertEquals(listOf("inbox", "notes", "travel"), firstDone.shown(listOf("inbox", "notes")))
        val bothDone = firstDone.answered(listOf("inbox", "notes")).heard()
        assertEquals(listOf("inbox", "notes", "travel"), bothDone.shown(listOf("inbox", "notes", "travel")))
        assertEquals(listOf("inbox"), bothDone.shown(listOf("inbox")))
    }

    @Test
    fun a_switch_flipped_on_and_off_quickly_does_not_flicker() {
        val hub = emptyList<String>()
        val on = Switches().one("notes", true, hub, all)
        val off = on.switches.one("notes", false, hub, all)
        assertEquals(Flip(2, emptyList()), off.flip)
        // The list of bots says [notes] for the first flip; the switch stays off.
        val firstDone = off.switches.heard().answered(listOf("notes"))
        assertEquals(hub, firstDone.shown(listOf("notes")))
        // Back where it was: the list may not change at all, so the answer settles it.
        val bothDone = firstDone.answered(hub)
        assertEquals(listOf("travel"), bothDone.shown(listOf("travel")))
    }

    @Test
    fun a_refused_earlier_flip_leaves_the_later_one_to_decide() {
        val hub = listOf("inbox")
        val first = Switches().one("notes", true, hub, all)
        val second = first.switches.one("travel", true, hub, all)
        val firstRefused = second.switches.refused(1, hub)
        assertEquals(listOf("inbox", "notes", "travel"), firstRefused.shown(hub))
        assertEquals(hub, firstRefused.refused(2, hub).shown(hub))
    }

    @Test
    fun rows_follow_the_hubs_order_and_keep_chosen_names_it_no_longer_has() {
        val rows = choiceRows(listOf("travel", "gone", "inbox", "gone"), all)
        assertEquals(listOf("inbox", "travel"), rows.chosen)
        assertEquals(listOf("gone"), rows.missing)
        assertEquals(listOf("notes"), rows.others)
    }

    @Test
    fun a_chosen_name_the_hub_no_longer_has_can_be_switched_off() {
        val hub = listOf("inbox", "gone")
        val off = Switches().one("gone", false, hub, all)
        assertEquals(Flip(1, listOf("inbox")), off.flip)
        val rows = choiceRows(off.switches.shown(hub)!!, all)
        assertEquals(emptyList<String>(), rows.missing)
        // Turning it back on is not offered: once off, it is no row at all.
        assertEquals(listOf("notes", "travel"), rows.others)
    }

    @Test
    fun adding_a_connector_already_chosen_sends_nothing_and_a_new_one_is_chosen_at_once() {
        val hub = listOf("github")
        val catalogue = listOf("github", "linear", "slack")
        assertNull(Switches().one("github", true, hub, catalogue).flip)
        val added = Switches().one("linear", true, hub, catalogue)
        assertEquals(Flip(1, listOf("github", "linear")), added.flip)
        assertEquals(listOf("github", "linear"), choiceRows(added.switches.shown(hub)!!, catalogue).chosen)
    }
}
