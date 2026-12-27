package dev.miniphant.app

/** From how many percent on a context is about to be full. */
private const val NEARLY_FULL = 80

/** Whether it is time to shorten a context that is full to [percent], null when that is not known. */
fun isNearlyFull(percent: Int?): Boolean = percent != null && percent >= NEARLY_FULL

/** A number of tokens in a few letters: `840`, `84k`, `1.2M`. */
fun tokens(count: ULong): String {
    if (count < 1_000uL) return count.toString()
    val thousands = (count + 500uL) / 1_000uL
    if (thousands < 1_000uL) return "${thousands}k"
    val tenths = (count + 50_000uL) / 100_000uL
    return if (tenths % 10uL == 0uL) "${tenths / 10uL}M" else "${tenths / 10uL}.${tenths % 10uL}M"
}
