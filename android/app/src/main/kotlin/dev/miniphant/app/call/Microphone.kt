package dev.miniphant.app.call

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AudioEffect
import android.media.audiofx.NoiseSuppressor
import android.os.Process
import androidx.core.content.ContextCompat
import dev.miniphant.app.R
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

/** Something about the phone's own microphone or sound that the user has to know. */
class CallProblem(message: String) : Exception(message)

/**
 * The microphone for the length of a call: it records without pause and
 * passes on what it hears, a few hundredths of a second at a time, as mono
 * 16-bit samples at [rate].
 *
 * It records the way a phone call does, with the bot's own voice from the
 * speaker and the room's noise taken out where the phone can do that.
 * Without it the bot would hear itself and take that for the user cutting
 * in.
 */
class Microphone(
    private val context: Context,
    private val rate: Int,
    private val send: (ByteArray) -> Unit,
    /** The phone stopped giving sound in the middle of the call. Called on the recording thread. */
    private val onLost: () -> Unit,
    /** How loud what was just heard is, from 0 to 1; 0 while it goes nowhere. Called on the recording thread. */
    private val onLevel: (Float) -> Unit,
) {
    /** While false, what is heard goes nowhere; recording goes on so that it can open again at once. */
    @Volatile
    var open = false

    @Volatile
    private var running = false
    private var recording: Thread? = null

    /** Starts recording. Fails with what to tell the user when the microphone cannot be had. */
    fun start() {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            throw CallProblem(context.getString(R.string.call_microphone_denied))
        }
        // The call's own rate where the phone records at it, which nearly
        // all do; otherwise the nearest it offers, converted.
        val recordRate = (listOf(rate) + FALLBACK_RATES)
            .firstOrNull { AudioRecord.getMinBufferSize(it, CHANNEL, ENCODING) > 0 }
            ?: throw busy()
        val pieceSamples = recordRate * PIECE_MILLIS / 1000
        val record = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            .setAudioFormat(
                AudioFormat.Builder().setSampleRate(recordRate).setChannelMask(CHANNEL).setEncoding(ENCODING).build(),
            )
            .setBufferSizeInBytes(
                maxOf(AudioRecord.getMinBufferSize(recordRate, CHANNEL, ENCODING), pieceSamples * 2 * BUFFERED_PIECES),
            )
            .build()
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            throw busy()
        }
        // The source asks for these already; switching them on by name
        // covers the phones where it does not.
        val effects = listOfNotNull<AudioEffect>(
            if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(record.audioSessionId) else null,
            if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(record.audioSessionId) else null,
        )
        for (effect in effects) effect.enabled = true
        record.startRecording()
        if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            effects.forEach(AudioEffect::release)
            record.release()
            throw busy()
        }
        running = true
        recording = thread(name = "call-microphone") {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val resampler = if (recordRate == rate) null else Resampler(recordRate, rate)
            val piece = ShortArray(pieceSamples)
            try {
                while (running) {
                    var filled = 0
                    while (filled < piece.size && running) {
                        val read = record.read(piece, filled, piece.size - filled)
                        if (read <= 0) return@thread onLost()
                        filled += read
                    }
                    if (!running || !open) {
                        onLevel(0f)
                        continue
                    }
                    onLevel(loudness(piece.sumOf { it.toDouble() * it }, piece.size))
                    val samples = resampler?.convert(piece) ?: piece
                    val bytes = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
                    bytes.asShortBuffer().put(samples)
                    send(bytes.array())
                }
            } finally {
                effects.forEach(AudioEffect::release)
                record.release()
            }
        }
    }

    fun stop() {
        running = false
        recording?.join()
        recording = null
    }

    private fun busy() = CallProblem(context.getString(R.string.call_microphone_busy))

    private companion object {
        const val CHANNEL = AudioFormat.CHANNEL_IN_MONO
        const val ENCODING = AudioFormat.ENCODING_PCM_16BIT

        /** Short enough to keep the conversation quick, long enough not to flood the connection. */
        const val PIECE_MILLIS = 20
        const val BUFFERED_PIECES = 8
        val FALLBACK_RATES = listOf(48_000, 44_100, 16_000)
    }
}
