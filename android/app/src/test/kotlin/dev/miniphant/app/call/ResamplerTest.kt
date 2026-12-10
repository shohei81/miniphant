package dev.miniphant.app.call

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ResamplerTest {
    private fun tone(rate: Int, hertz: Int, millis: Int, amplitude: Int = 10_000): ShortArray =
        ShortArray(rate * millis / 1000) { n -> (amplitude * sin(2 * PI * hertz * n / rate)).toInt().toShort() }

    /** The largest distance between [samples] and a tone of [hertz] at [rate], allowing for a constant delay. */
    private fun distance(samples: ShortArray, rate: Int, hertz: Int, amplitude: Int): Int {
        val reference = { delay: Double, n: Int -> amplitude * sin(2 * PI * hertz * (n - delay) / rate) }
        return (0..40).minOf { tenths ->
            // The first samples are the filter filling up.
            (20 until samples.size).maxOf { n -> abs(samples[n] - reference(tenths / 10.0, n)).toInt() }
        }
    }

    @Test
    fun halving_the_rate_keeps_a_voice_tone() {
        val converted = Resampler(48_000, 24_000).convert(tone(48_000, hertz = 440, millis = 500))
        assertEquals(12_000, converted.size)
        // Averaging two samples costs a 440 Hz tone a tenth of a percent.
        assertTrue(distance(converted, 24_000, 440, amplitude = 10_000) < 120)
    }

    @Test
    fun raising_the_rate_fills_in_between() {
        val converted = Resampler(16_000, 24_000).convert(tone(16_000, hertz = 440, millis = 500))
        assertTrue(abs(converted.size - 12_000) <= 1)
        assertTrue(distance(converted, 24_000, 440, amplitude = 10_000) < 120)
    }

    @Test
    fun a_rate_that_does_not_divide_evenly() {
        val converted = Resampler(44_100, 24_000).convert(tone(44_100, hertz = 440, millis = 1_000))
        assertTrue(abs(converted.size - 24_000) <= 1)
        assertTrue(distance(converted, 24_000, 440, amplitude = 10_000) < 200)
    }

    @Test
    fun pieces_join_without_a_seam() {
        // Pieces of 20 ms, and pieces of a length that leaves a fraction over every time.
        for ((rate, pieceSamples) in listOf(48_000 to 960, 44_100 to 441)) {
            val whole = tone(rate, hertz = 300, millis = 400)
            val atOnce = Resampler(rate, 24_000).convert(whole)
            val resampler = Resampler(rate, 24_000)
            val inPieces = whole.asList().chunked(pieceSamples)
                .flatMap { resampler.convert(it.toShortArray()).asList() }
            assertEquals(atOnce.size, inPieces.size)
            assertTrue(atOnce.indices.all { abs(atOnce[it] - inPieces[it]) <= 1 })
        }
    }

    @Test
    fun what_would_fold_back_into_the_voice_is_turned_down() {
        // At 24 kHz a 23 kHz tone would come out as one of 1 kHz, in the middle of speech.
        val converted = Resampler(48_000, 24_000).convert(tone(48_000, hertz = 23_000, millis = 100))
        assertTrue(converted.drop(20).maxOf { abs(it.toInt()) } < 1_000)
    }
}
