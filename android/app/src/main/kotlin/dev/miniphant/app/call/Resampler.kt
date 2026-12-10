package dev.miniphant.app.call

import kotlin.math.floor
import kotlin.math.roundToInt

/**
 * Brings a stream of mono samples from one rate to another, for a
 * microphone that does not record at the rate a call wants. Good enough for
 * speech: neighbouring samples are averaged before the rate is lowered, so
 * that what the lower rate cannot carry does not fold back into the voice,
 * and the samples in between are found on the straight line between two.
 *
 * Feed it the stream piece by piece; it carries over what it needs.
 */
class Resampler(from: Int, to: Int) {
    private val step = from.toDouble() / to

    /** How many samples are averaged; one when the rate is not lowered. */
    private val span = maxOf(1, step.roundToInt())
    private val recent = IntArray(span)
    private var recentSum = 0
    private var recentAt = 0

    /** Where the next output sample lies, counted in input samples from the start of the next piece. */
    private var position = 0.0

    /** The last smoothed sample of the piece before, which the first output of a piece may lie after. */
    private var carried = 0f

    fun convert(piece: ShortArray): ShortArray {
        val smooth = FloatArray(piece.size) { index ->
            recentSum += piece[index] - recent[recentAt]
            recent[recentAt] = piece[index].toInt()
            recentAt = (recentAt + 1) % span
            recentSum.toFloat() / span
        }
        val converted = ShortArray(((piece.size - position) / step).toInt() + 1)
        var count = 0
        while (true) {
            val before = floor(position).toInt()
            if (before + 1 >= smooth.size) break
            val left = if (before < 0) carried else smooth[before]
            val right = smooth[before + 1]
            converted[count++] = (left + (right - left) * (position - before).toFloat()).roundToInt().toShort()
            position += step
        }
        position -= smooth.size
        if (smooth.isNotEmpty()) carried = smooth.last()
        return converted.copyOf(count)
    }
}
