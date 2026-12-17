package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.fail
import org.junit.Test

class SwitchesTest {
    private val all = listOf("inbox", "notes", "travel")

    /** What the hub's list numbered [list] says. */
    private fun said(names: List<String>?, list: Int = 1) = HubChoice(names, list)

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
        val hub = said(listOf("inbox"))
        val flipped = Switches().one("notes", true, hub, all)
        assertEquals(Flip(1, listOf("inbox", "notes")), flipped.flip)
        assertEquals(listOf("inbox", "notes"), flipped.switches.shown(hub))

        val every = Switches().every(false, said(null), all)
        assertEquals(Flip(1, all), every.flip)
        assertEquals(all, every.switches.shown(said(null)))
        assertNull(every.switches.every(true, said(null), all).switches.shown(said(null)))
    }

    @Test
    fun a_flip_that_changes_nothing_sends_nothing() {
        val hub = said(listOf("inbox"))
        val switches = Switches()
        val flipped = switches.one("inbox", true, hub, all)
        assertNull(flipped.flip)
        assertSame(switches, flipped.switches)
        assertNull(switches.every(true, said(null), all).flip)
    }

    @Test
    fun a_refused_flip_goes_back_to_the_hubs_choice() {
        val hub = said(listOf("inbox"))
        val flipped = Switches().one("inbox", false, hub, all)
        assertEquals(emptyList<String>(), flipped.switches.shown(hub))
        assertEquals(hub.names, flipped.switches.refused(1, hub).shown(hub))

        val every = Switches().every(true, hub, all)
        assertEquals(hub.names, every.switches.refused(1, hub).shown(hub))
    }

    @Test
    fun the_flip_stays_until_the_hub_lists_again_after_its_answer_then_the_hub_has_the_last_word() {
        val before = said(listOf("inbox"))
        val flipped = Switches().one("travel", true, before, all)
        // Answered before the list the flip changed came: that list is not shown again.
        val answered = flipped.switches.answered(before)
        assertEquals(listOf("inbox", "travel"), answered.shown(before))
        // The hub keeps it sorted; the switches follow whatever it says from then on.
        assertEquals(listOf("inbox", "travel"), answered.shown(said(listOf("inbox", "travel"), 2)))
        assertEquals(listOf("notes"), answered.shown(said(listOf("notes"), 3)))
    }

    @Test
    fun a_list_that_already_says_so_when_answered_settles_the_flip() {
        val flipped = Switches().one("inbox", true, said(listOf("travel")), all)
        // The list came before the page took the answer, sorted: [inbox, travel] for [travel, inbox].
        val answered = flipped.switches.answered(said(listOf("inbox", "travel"), 2))
        assertEquals(listOf("notes"), answered.shown(said(listOf("notes"), 2)))
    }

    @Test
    fun another_devices_choice_wins_once_every_flip_is_answered() {
        val hub = said(listOf("inbox"))
        val answered = Switches().one("notes", true, hub, all).switches.answered(hub)
        assertEquals(listOf("travel"), answered.shown(said(listOf("travel"), 2)))
    }

    @Test
    fun a_quick_second_flip_builds_on_the_first_and_decides() {
        val hub = said(listOf("inbox"))
        val first = Switches().one("notes", true, hub, all)
        val second = first.switches.one("travel", true, hub, all)
        assertEquals(Flip(2, listOf("inbox", "notes", "travel")), second.flip)
        // The hub's word on the first flip does not undo the second.
        val firstDone = second.switches.answered(hub)
        val firstListed = said(listOf("inbox", "notes"), 2)
        assertEquals(listOf("inbox", "notes", "travel"), firstDone.shown(firstListed))
        val bothDone = firstDone.answered(firstListed)
        assertEquals(listOf("inbox", "notes", "travel"), bothDone.shown(firstListed))
        assertEquals(listOf("inbox", "notes", "travel"), bothDone.shown(said(listOf("inbox", "notes", "travel"), 3)))
        assertEquals(listOf("inbox"), bothDone.shown(said(listOf("inbox"), 4)))
    }

    @Test
    fun a_switch_flipped_on_and_off_quickly_does_not_flicker() {
        val hub = said(emptyList())
        val on = Switches().one("notes", true, hub, all)
        val off = on.switches.one("notes", false, hub, all)
        assertEquals(Flip(2, emptyList()), off.flip)
        // The hub answers the first flip, then lists [notes]; the switch stays off.
        val firstDone = off.switches.answered(hub)
        val listed = said(listOf("notes"), 2)
        assertEquals(emptyList<String>(), firstDone.shown(listed))
        // The answer to the second comes before the list it changed: [notes] is older than that answer.
        val bothDone = firstDone.answered(listed)
        assertEquals(emptyList<String>(), bothDone.shown(listed))
        assertEquals(emptyList<String>(), bothDone.shown(said(emptyList(), 3)))
        assertEquals(listOf("travel"), bothDone.shown(said(listOf("travel"), 4)))
    }

    @Test
    fun a_refused_earlier_flip_leaves_the_later_one_to_decide() {
        val hub = said(listOf("inbox"))
        val first = Switches().one("notes", true, hub, all)
        val second = first.switches.one("travel", true, hub, all)
        val firstRefused = second.switches.refused(1, hub)
        assertEquals(listOf("inbox", "notes", "travel"), firstRefused.shown(hub))
        assertEquals(hub.names, firstRefused.refused(2, hub).shown(hub))
    }

    @Test
    fun a_switch_flipped_on_and_off_shows_only_the_last_flip_whatever_the_hub_and_refreshes_do_meanwhile() {
        val notes = Act("notes", true)
        everyOrder(listOf("inbox"), listOf(notes, notes.flipped(), notes))
        everyOrder(listOf("notes"), listOf(notes.flipped(), notes, notes.flipped()))
        everyOrder(null, listOf(Act(null, false), Act(null, true), Act(null, false)))
    }

    @Test
    fun flips_of_several_switches_show_only_the_last_choice_whatever_the_hub_and_refreshes_do_meanwhile() {
        everyOrder(listOf("inbox"), listOf(Act("notes", true), Act("travel", true), Act("inbox", false)))
        everyOrder(null, listOf(Act(null, false), Act("notes", false), Act(null, true)))
        everyOrder(listOf("travel"), listOf(Act(null, true), Act(null, false), Act("travel", false)))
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
        val hub = said(listOf("inbox", "gone"))
        val off = Switches().one("gone", false, hub, all)
        assertEquals(Flip(1, listOf("inbox")), off.flip)
        val rows = choiceRows(off.switches.shown(hub)!!, all)
        assertEquals(emptyList<String>(), rows.missing)
        // Turning it back on is not offered: once off, it is no row at all.
        assertEquals(listOf("notes", "travel"), rows.others)
    }

    @Test
    fun adding_a_connector_already_chosen_sends_nothing_and_a_new_one_is_chosen_at_once() {
        val hub = said(listOf("github"))
        val catalogue = listOf("github", "linear", "slack")
        assertNull(Switches().one("github", true, hub, catalogue).flip)
        val added = Switches().one("linear", true, hub, catalogue)
        assertEquals(Flip(1, listOf("github", "linear")), added.flip)
        assertEquals(listOf("github", "linear"), choiceRows(added.switches.shown(hub)!!, catalogue).chosen)
    }

    /** The switch of [name] set to [on]; with no name, the one for every one. */
    private data class Act(val name: String?, val on: Boolean) {
        fun flipped() = copy(on = !on)
    }

    /** One moment while a page's flips are on their way, as the phone and the hub see it. */
    private data class Moment(
        val switches: Switches,
        /** The choice the user last made. */
        val chosen: List<String>?,
        val made: Int,
        /** Flipped, and not yet sent: the page sends one once the one before is answered. */
        val queued: List<Flip>,
        /** Sent, and not yet taken by the hub. */
        val sending: Flip?,
        /** Taken; its answer has come, and the page has not taken it in yet. */
        val answering: Flip?,
        /** The hub's own choice. */
        val hub: List<String>?,
        /** The hub took a flip that changed its choice, and has not sent its list since. */
        val owed: Boolean,
        /** The hub's list as it last came to the phone. */
        val heard: HubChoice,
        /** How many more times the hub may send its list for something else. */
        val refreshes: Int,
    )

    /**
     * Goes through every order in which [acts] made on the page from [start],
     * the hub's work on them and its lists of bots can come. The page sends
     * a flip once the one before is answered; the hub takes it, answers, and
     * sends the list it changed right after (sorted, as the hub keeps it). It
     * may also send its list for something else at any time, saying its own
     * choice then, which also puts a list owed before its answer is taken in.
     * Throughout, the switches must show the last choice made; once every
     * flip is answered, the hub has the last word.
     */
    private fun everyOrder(start: List<String>?, acts: List<Act>) {
        fun same(a: List<String>?, b: List<String>?) = a?.toSet() == b?.toSet()

        fun explore(now: Moment, path: List<String>) {
            val shown = now.switches.shown(now.heard)
            if (!same(shown, now.chosen)) fail("after ${path.joinToString()}: shows $shown, not ${now.chosen}")
            var done = true
            if (now.made < acts.size) {
                done = false
                val act = acts[now.made]
                val flipped = if (act.name == null) {
                    now.switches.every(act.on, now.heard, all)
                } else {
                    now.switches.one(act.name, act.on, now.heard, all)
                }
                val chosen = if (act.name == null) everyOne(act.on, all) else chosenAfter(now.chosen, all, act.name, act.on)
                val queued = now.queued + listOfNotNull(flipped.flip)
                explore(
                    now.copy(switches = flipped.switches, chosen = chosen, made = now.made + 1, queued = queued),
                    path + "flip $act",
                )
            }
            if (now.queued.isNotEmpty() && now.sending == null && now.answering == null) {
                done = false
                explore(now.copy(queued = now.queued.drop(1), sending = now.queued.first()), path + "send")
            }
            val sending = now.sending
            if (sending != null) {
                done = false
                val hub = sending.names?.distinct()?.sorted()
                val owed = now.owed || !same(hub, now.hub)
                explore(now.copy(sending = null, answering = sending, hub = hub, owed = owed), path + "answer ${sending.number}")
            }
            if (now.answering != null) {
                done = false
                explore(now.copy(switches = now.switches.answered(now.heard), answering = null), path + "take answer")
            }
            val list = HubChoice(now.hub, now.heard.list + 1)
            if (now.owed) {
                done = false
                explore(now.copy(owed = false, heard = list), path + "list ${now.hub}")
            }
            if (now.refreshes > 0) {
                explore(now.copy(owed = false, heard = list, refreshes = now.refreshes - 1), path + "refresh ${now.hub}")
            }
            if (done) {
                val another = HubChoice(listOf("travel"), now.heard.list + 1)
                assertEquals("after ${path.joinToString()}", another.names, now.switches.shown(another))
            }
        }

        val first = HubChoice(start, 1)
        explore(Moment(Switches(), start, 0, emptyList(), null, null, start, false, first, 2), emptyList())
    }
}
