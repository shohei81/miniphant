package dev.miniphant.app

import org.json.JSONArray
import org.json.JSONObject
import uniffi.mphant_ffi.AgentAccount
import uniffi.mphant_ffi.AgentModel
import uniffi.mphant_ffi.Harness
import uniffi.mphant_ffi.SetUpStep

/** What a session is started with: an agent, empty for a shell, and the model and effort chosen for it; null is what the agent takes by itself. */
data class Start(val agent: String, val model: String? = null, val effort: String? = null)

/** What the user chose for the session to come; null where they have not, and an empty model or effort is the agent's own. */
data class Picked(val agent: String? = null, val model: String? = null, val effort: String? = null)

/** What was started on this phone before, to begin the next session with. */
data class Starts(
    /** The last one, wherever. */
    val last: Start? = null,
    /** The last one of each agent, by its name. */
    val agents: Map<String, Start> = emptyMap(),
    /** The last one in each folder, by [placeOf] it, the latest first. */
    val folders: Map<String, Start> = emptyMap(),
) {
    /** With [start] as the last one in [place]. */
    fun after(place: String, start: Start) = Starts(
        last = start,
        agents = agents + (start.agent to start),
        folders = (listOf(place to start) + (folders - place).toList()).take(FOLDERS).toMap(),
    )

    /**
     * What starts now in [place]: what the user [picked], else what ran there
     * last, else what ran last anywhere, as far as [harnesses] still offer it.
     */
    fun next(picked: Picked, place: String?, harnesses: List<Harness>): Start {
        val there = place?.let(folders::get)
        val ready = harnesses.filter { it.ready }
        val agent = listOfNotNull(picked.agent, there?.agent, last?.agent)
            .find { name -> name.isEmpty() || ready.any { it.name == name } }
            ?: ready.firstOrNull()?.name.orEmpty()
        val harness = ready.find { it.name == agent } ?: return Start(agent)
        val before = there?.takeIf { it.agent == agent } ?: agents[agent]
        // What was picked for an agent that cannot be used says nothing of another.
        val own = picked.takeIf { it.agent == null || it.agent == agent }
        val model = (own?.model ?: before?.model)?.takeIf { id -> harness.models.any { it.id == id } }
        val effort = (own?.effort ?: before?.effort)?.takeIf { it in harness.runs(model)?.efforts.orEmpty() }
        return Start(agent, model, effort)
    }

    fun encode(): String = JSONObject()
        .put("last", last?.let(::encode))
        .put("agents", JSONArray(agents.values.map(::encode)))
        .put("folders", JSONArray(folders.map { (place, start) -> encode(start).put("place", place) }))
        .toString()

    companion object {
        /** How many folders are remembered. */
        private const val FOLDERS = 200

        /** What stands for the folder [path] of a machine. */
        fun placeOf(machineId: String, path: String) = "$machineId $path"

        fun decode(text: String): Starts {
            val saved = JSONObject(text)
            return Starts(
                last = saved.optJSONObject("last")?.let(::start),
                agents = saved.getJSONArray("agents").objects().map(::start).associateBy { it.agent },
                folders = saved.getJSONArray("folders").objects().associate { it.getString("place") to start(it) },
            )
        }

        private fun encode(start: Start) = JSONObject().put("agent", start.agent).put("model", start.model).put("effort", start.effort)

        private fun start(saved: JSONObject) = Start(
            saved.getString("agent"),
            saved.optString("model").ifEmpty { null },
            saved.optString("effort").ifEmpty { null },
        )

        private fun JSONArray.objects(): List<JSONObject> = List(length(), ::getJSONObject)
    }
}

/** A session can be started with it as it is. */
val Harness.ready: Boolean get() = installed && account != AgentAccount.SignedOut

/** What it lacks, as far as the hub can do something about it. */
val Harness.lacks: SetUpStep?
    get() = (if (installed) SetUpStep.SIGN_IN else SetUpStep.INSTALL).takeIf { !ready && it in steps }

/** The model that runs when [chosen] is, null for the agent's own, as far as it is known. */
fun Harness.runs(chosen: String?): AgentModel? = models.find { it.id == (chosen ?: defaultModel) }

/** The effort [model] runs with when none is chosen, as far as it is known. */
fun Harness.ownEffort(model: AgentModel): String? = defaultEffort?.takeIf { it in model.efforts } ?: model.defaultEffort

/** The models whose name, id or detail has the letters of [query] in order, those with the query as it is first; all without one. */
fun modelsFor(query: String, models: List<AgentModel>): List<AgentModel> {
    val wanted = query.filterNot { it.isWhitespace() }
    if (wanted.isEmpty()) return models
    val told = { model: AgentModel -> "${model.title} ${model.id} ${model.detail.orEmpty()}" }
    return models.filter { hasInOrder(told(it), wanted) }.sortedBy { !told(it).contains(query.trim(), ignoreCase = true) }
}
