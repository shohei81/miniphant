package dev.miniphant.app.call

import kotlin.math.sqrt

/** Brings ordinary speech, a tenth to a quarter of the loudest a sample can be, to between four and seven tenths. */
private const val GAIN = 1.3

/**
 * How loud a stretch of 16-bit sound is, from 0 for silence to 1. Quiet
 * sound is drawn out and loud sound held back, the way it is heard, so that
 * both a murmur and a raised voice show. [squares] is the sum of the squared
 * samples and [count] how many there were.
 */
internal fun loudness(squares: Double, count: Int): Float {
    if (count == 0) return 0f
    val level = sqrt(squares / count) / Short.MAX_VALUE
    return (sqrt(level) * GAIN).toFloat().coerceIn(0f, 1f)
}
