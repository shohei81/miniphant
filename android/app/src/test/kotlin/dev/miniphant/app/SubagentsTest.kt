package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.Subagent
import uniffi.mphant_ffi.SubagentStatus

class SubagentsTest {
    private fun one(id: String, parent: String? = null, status: SubagentStatus = SubagentStatus.DONE, started: Int? = null, ended: Int? = null) =
        Subagent(id, id, null, status, null, started?.toULong(), ended?.toULong(), parent, true)

    private fun tree(vararg subagents: Subagent) = treeOf(subagents.toList()).map { "${"-".repeat(it.depth)}${it.subagent.id}" }

    @Test
    fun those_at_work_come_first_and_each_stands_under_the_one_that_started_it() {
        assertEquals(
            listOf("old", "-child", "--grandchild", "-other", "new"),
            tree(
                one("grandchild", "child", SubagentStatus.WORKING),
                one("new"),
                one("other", "old"),
                one("child", "old"),
                one("old"),
            ),
        )
    }

    @Test
    fun one_whose_own_agent_is_not_listed_is_not_lost() {
        assertEquals(listOf("b", "a"), tree(one("b", "gone"), one("a")))
    }

    @Test
    fun a_subagent_is_found_again_by_its_session() {
        val key = SessionKey("mac", "3").of("a/b")
        assertEquals(SessionKey("mac", "3"), key.main)
        assertEquals("a/b", key.subagent)
    }

    @Test
    fun it_counts_up_only_while_it_works() {
        assertEquals(5_000uL, one("a", status = SubagentStatus.WORKING, started = 10).tookMillis(15_000))
        assertEquals(2_000uL, one("a", started = 10, ended = 12).tookMillis(15_000))
        // Nobody knows when it ended.
        assertEquals(null, one("a", status = SubagentStatus.UNKNOWN, started = 10).tookMillis(15_000))
        // The clocks of the machine and the phone differ.
        assertEquals(0uL, one("a", status = SubagentStatus.WORKING, started = 20).tookMillis(15_000))
    }
}
