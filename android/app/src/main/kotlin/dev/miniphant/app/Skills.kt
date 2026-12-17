package dev.miniphant.app

/**
 * The skills a bot may follow once the user flipped the switch of [skill]:
 * the [chosen] ones (null for every one) with it added or taken away. From
 * every skill, turning one off keeps the rest of [all].
 */
fun skillsAfter(chosen: List<String>?, all: List<String>, skill: String, on: Boolean): List<String> {
    val now = chosen ?: all
    return if (on) {
        if (skill in now) now else now + skill
    } else {
        now - skill
    }
}

/** What the bot may follow once the switch for every skill is [on]: null, or each one there is now. */
fun everySkill(on: Boolean, all: List<String>): List<String>? = if (on) null else all

/**
 * The skill switches of one bot's page, which move as soon as one is
 * flipped. Each flip's choice goes to the hub at once and is shown until
 * the hub has answered every flip and its list of bots has spoken: then the
 * hub's choice is shown again, whoever made it. A refused last flip puts
 * the switches back to the hub's choice; an earlier one is left to the
 * flips after it, which carry the whole choice.
 */
class SkillSwitches private constructor(
    /** The choice last flipped to, while it stands in for the hub's. */
    private val wanted: Chosen?,
    /** How many flips were sent, numbering each. */
    private val sent: Int,
    /** How many flips the hub has not answered yet. */
    private val waiting: Int,
) {
    /** Switches showing the hub's choice. */
    constructor() : this(null, 0, 0)

    /** The choice the switches show while the hub's list of bots says [hub]: null for every skill. */
    fun shown(hub: List<String>?): List<String>? = if (wanted != null) wanted.skills else hub

    /** The switch for every skill set to [on], with [all] the machine has. */
    fun every(on: Boolean, hub: List<String>?, all: List<String>): Flipped = flip(everySkill(on, all), hub)

    /** The switch of [skill] set to [on], on top of what the switches show. */
    fun skill(skill: String, on: Boolean, hub: List<String>?, all: List<String>): Flipped =
        flip(skillsAfter(shown(hub), all, skill, on), hub)

    /** The hub took a flip; its list of bots says [hub] so far. */
    fun answered(hub: List<String>?): SkillSwitches = copy(waiting = waiting - 1).settled(hub)

    /** The hub refused flip [number]; its list of bots says [hub] so far. */
    fun refused(number: Int, hub: List<String>?): SkillSwitches {
        val left = copy(waiting = waiting - 1)
        return if (number == sent) left.copy(wanted = null) else left.settled(hub)
    }

    /** The hub's list of bots changed. Once every flip is answered, its word is the last. */
    fun heard(): SkillSwitches = if (waiting == 0 && wanted != null) copy(wanted = null) else this

    private fun flip(next: List<String>?, hub: List<String>?): Flipped {
        if (sameSkills(next, shown(hub))) return Flipped(this, null)
        val number = sent + 1
        return Flipped(copy(wanted = Chosen(next), sent = number, waiting = waiting + 1), Flip(number, next))
    }

    /** With every flip answered, the hub's list already saying the same leaves nothing to wait for. */
    private fun settled(hub: List<String>?): SkillSwitches =
        if (waiting == 0 && wanted != null && sameSkills(wanted.skills, hub)) copy(wanted = null) else this

    private fun copy(wanted: Chosen? = this.wanted, sent: Int = this.sent, waiting: Int = this.waiting) =
        SkillSwitches(wanted, sent, waiting)

    /** A choice of skills: null for every one. */
    private data class Chosen(val skills: List<String>?)
}

/** What a flip did: the switches now, and what to send, null when it changed nothing. */
data class Flipped(val switches: SkillSwitches, val flip: Flip?)

/** A choice to send the hub (null [skills] for every one), numbered in the order flipped. */
data class Flip(val number: Int, val skills: List<String>?)

/** The hub keeps a choice sorted and without repeats, so order and repeats do not count. */
private fun sameSkills(a: List<String>?, b: List<String>?): Boolean =
    if (a == null || b == null) a == b else a.toSet() == b.toSet()

/**
 * How much to shrink a picture of [width]×[height] while decoding it, a power
 * of two as Android's decoder wants, so that neither side is over [max] pixels
 * more than twice; 0 when the size says it is not a picture at all.
 */
fun pictureSampleSize(width: Int, height: Int, max: Int): Int {
    if (width <= 0 || height <= 0) return 0
    var sample = 1
    while (width / (sample * 2) >= max || height / (sample * 2) >= max) sample *= 2
    return sample
}

/** The bytes start as a JPEG does; anything else is not decoded. */
fun looksLikeJpeg(bytes: ByteArray): Boolean =
    bytes.size > 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()
