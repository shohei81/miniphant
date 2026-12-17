package dev.miniphant.app

/**
 * What a bot may use once the user flipped the switch of [name]: the
 * [chosen] ones (null for every one) with it added or taken away. From
 * every one, turning one off keeps the rest of [all].
 */
fun chosenAfter(chosen: List<String>?, all: List<String>, name: String, on: Boolean): List<String> {
    val now = chosen ?: all
    return if (on) {
        if (name in now) now else now + name
    } else {
        now - name
    }
}

/** What the bot may use once the switch for every one is [on]: null, or each one there is now. */
fun everyOne(on: Boolean, all: List<String>): List<String>? = if (on) null else all

/**
 * The rows of a [chosen] list against [all] the hub has, in the hub's order:
 * those chosen, those chosen the hub has none of (any more), still listed so
 * they can be switched off, and the rest.
 */
data class ChoiceRows(val chosen: List<String>, val missing: List<String>, val others: List<String>)

fun choiceRows(chosen: List<String>, all: List<String>): ChoiceRows {
    val picked = chosen.toSet()
    val there = all.toSet()
    val (mine, others) = all.partition { it in picked }
    return ChoiceRows(mine, chosen.filter { it !in there }.distinct(), others)
}

/**
 * A bot's choice as the hub's list of bots says it: [names], null for every
 * one, in the list numbered [list], the hub's lists numbered as they come.
 */
data class HubChoice(val names: List<String>?, val list: Int)

/**
 * The switches of one bot's page for a choice of names (its skills or its
 * connectors), which move as soon as one is flipped. Each flip's choice goes
 * to the hub at once and is shown until the hub has answered every flip and
 * sent its list of bots after the last answer: then the hub's choice is
 * shown again, whoever made it. A refused last flip puts the switches back
 * to the hub's choice; an earlier one is left to the flips after it, which
 * carry the whole choice.
 *
 * The hub answers a flip first and sends the list it changed right after,
 * so a list that came before the answer to the last flip still says an
 * earlier choice: shown again, the switch would go back for a moment.
 */
class Switches private constructor(
    /** The choice last flipped to, while it stands in for the hub's. */
    private val wanted: Chosen?,
    /** How many flips were sent, numbering each. */
    private val sent: Int,
    /** How many flips the hub has not answered yet. */
    private val waiting: Int,
    /** With every flip answered, the hub's last list then: the lists after it say what it made of them. */
    private val answeredAt: Int,
) {
    /** Switches showing the hub's choice. */
    constructor() : this(null, 0, 0, 0)

    /** The choice the switches show while the hub's list of bots says [hub]: null for every one. */
    fun shown(hub: HubChoice): List<String>? =
        if (wanted == null || waiting == 0 && hub.list > answeredAt) hub.names else wanted.names

    /** The switch for every one set to [on], with [all] the machine has. */
    fun every(on: Boolean, hub: HubChoice, all: List<String>): Flipped = flip(everyOne(on, all), hub)

    /** The switch of [name] set to [on], on top of what the switches show. */
    fun one(name: String, on: Boolean, hub: HubChoice, all: List<String>): Flipped =
        flip(chosenAfter(shown(hub), all, name, on), hub)

    /** The hub took a flip; its list of bots says [hub] so far. */
    fun answered(hub: HubChoice): Switches = copy(waiting = waiting - 1).settled(hub)

    /** The hub refused flip [number]; its list of bots says [hub] so far. */
    fun refused(number: Int, hub: HubChoice): Switches {
        val left = copy(waiting = waiting - 1)
        return if (number == sent) left.copy(wanted = null) else left.settled(hub)
    }

    private fun flip(next: List<String>?, hub: HubChoice): Flipped {
        if (sameChoice(next, shown(hub))) return Flipped(this, null)
        val number = sent + 1
        return Flipped(copy(wanted = Chosen(next), sent = number, waiting = waiting + 1), Flip(number, next))
    }

    /**
     * With every flip answered, a list that already says the last choice
     * leaves nothing to wait for; any other came before the hub's word on it.
     */
    private fun settled(hub: HubChoice): Switches = when {
        waiting > 0 || wanted == null -> this
        sameChoice(wanted.names, hub.names) -> copy(wanted = null)
        else -> copy(answeredAt = hub.list)
    }

    private fun copy(
        wanted: Chosen? = this.wanted,
        sent: Int = this.sent,
        waiting: Int = this.waiting,
        answeredAt: Int = this.answeredAt,
    ) = Switches(wanted, sent, waiting, answeredAt)

    /** A choice of names: null for every one. */
    private data class Chosen(val names: List<String>?)
}

/** What a flip did: the switches now, and what to send, null when it changed nothing. */
data class Flipped(val switches: Switches, val flip: Flip?)

/** A choice to send the hub (null [names] for every one), numbered in the order flipped. */
data class Flip(val number: Int, val names: List<String>?)

/** The hub keeps a choice sorted and without repeats, so order and repeats do not count. */
private fun sameChoice(a: List<String>?, b: List<String>?): Boolean =
    if (a == null || b == null) a == b else a.toSet() == b.toSet()
