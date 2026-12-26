package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.AgentAccount
import uniffi.mphant_ffi.AgentModel
import uniffi.mphant_ffi.Harness
import uniffi.mphant_ffi.SetUpStep

class StartsTest {
    private fun model(id: String, vararg efforts: String, own: String? = null) = AgentModel(id, id, null, efforts.toList(), own)

    private fun harness(
        name: String,
        models: List<AgentModel> = emptyList(),
        default: String? = null,
        installed: Boolean = true,
        account: AgentAccount = AgentAccount.Unknown,
        effort: String? = null,
    ) = Harness(name, name, installed, null, account, models, default, effort, null, listOf(SetUpStep.INSTALL, SetUpStep.SIGN_IN))

    private val claude = harness("claude", listOf(model("opus", "low", "high"), model("haiku")), default = "opus")
    private val codex = harness("codex", listOf(model("gpt", "low", "medium")), default = "gpt")
    private val grok = harness("grok", account = AgentAccount.SignedOut)
    private val all = listOf(grok, claude, codex)

    private val starts = Starts()
        .after("mac /api", Start("codex", "gpt", "low"))
        .after("mac /site", Start("claude", "opus", "high"))

    @Test
    fun a_folder_begins_with_what_ran_there_last_and_others_with_the_last_one() {
        assertEquals(Start("codex", "gpt", "low"), starts.next(Picked(), "mac /api", all))
        assertEquals(Start("claude", "opus", "high"), starts.next(Picked(), "mac /new", all))
        // The same path on another machine is another folder.
        assertEquals(Start("claude", "opus", "high"), starts.next(Picked(), "linux /api", all))
        assertEquals(Start("claude"), Starts().next(Picked(), null, all))
    }

    @Test
    fun an_agent_that_is_picked_brings_its_own_model_and_effort_and_holds_in_every_folder() {
        assertEquals(Start("codex", "gpt", "low"), starts.next(Picked("codex"), "mac /site", all))
        assertEquals(Start("claude", "haiku"), starts.next(Picked("claude", "haiku", "high"), "mac /api", all))
        assertEquals(Start("claude", null, "low"), starts.next(Picked("claude", "", "low"), "mac /site", all))
        assertEquals(Start(""), starts.next(Picked(""), "mac /site", all))
    }

    @Test
    fun what_is_no_longer_on_offer_is_left_out() {
        val fewer = listOf(claude.copy(models = listOf(model("sonnet", "low")), defaultModel = "sonnet"))
        assertEquals(Start("claude"), starts.next(Picked(), "mac /site", fewer))
        assertEquals(Start("claude"), starts.next(Picked(), "mac /api", fewer))
        assertEquals(Start(""), starts.next(Picked(), "mac /api", listOf(grok)))
    }

    @Test
    fun an_agent_that_cannot_be_used_is_not_started() {
        // Picked before it was signed in to, it is what starts once it was.
        assertEquals(Start("claude", "opus", "high"), starts.next(Picked("grok"), "mac /site", all))
        assertEquals(Start("grok"), starts.next(Picked("grok"), "mac /site", listOf(grok.copy(account = AgentAccount.SignedIn("Grok")))))
        assertEquals(SetUpStep.SIGN_IN, grok.lacks)
        assertEquals(SetUpStep.INSTALL, harness("amp", installed = false).lacks)
        assertEquals(null, claude.lacks)
    }

    @Test
    fun the_effort_of_an_agent_counts_before_the_one_of_its_model() {
        val model = model("opus", "low", "high", own = "high")
        assertEquals("low", harness("a", listOf(model), effort = "low").ownEffort(model))
        assertEquals("high", harness("a", listOf(model), effort = "max").ownEffort(model))
    }

    @Test
    fun a_folder_that_was_used_again_is_remembered_once() {
        val again = starts.after("mac /api", Start(""))
        assertEquals(listOf("mac /api", "mac /site"), again.folders.keys.toList())
        assertEquals(Start(""), again.last)
        assertEquals(Start("codex", "gpt", "low"), again.agents["codex"])
    }

    @Test
    fun a_long_list_of_models_is_searched_by_letters() {
        val models = listOf(model("openai/gpt-6-mini"), model("openai/gpt-6"), model("x/grokpt6"))
        assertEquals(listOf("openai/gpt-6-mini", "openai/gpt-6", "x/grokpt6"), modelsFor("gpt6", models).map { it.id })
        assertEquals(listOf("openai/gpt-6-mini"), modelsFor("gpt mini", models).map { it.id })
        assertEquals(models, modelsFor(" ", models))
    }
}
