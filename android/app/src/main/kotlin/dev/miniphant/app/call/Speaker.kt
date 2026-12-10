package dev.miniphant.app.call

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Process
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Plays the bot's voice during a call: pieces of mono 16-bit samples at
 * [rate], in the order they come and without gaps between them. Pieces
 * arrive in bursts, faster than they are heard, so they wait in a queue,
 * and [hush] empties it the moment the user talks over the bot.
 */
class Speaker(
    private val rate: Int,
    attributes: AudioAttributes,
    /** How loud what is being played is, from 0 to 1. Called on the playing thread. */
    private val onLevel: (Float) -> Unit,
) {
    private val track: AudioTrack
    private val queue = LinkedBlockingQueue<ByteArray>()

    /** Guards the two counters and every change to what the track holds. */
    private val lock = Any()
    private var hushes = 0

    /** Samples given to the track since it was last emptied. */
    private var written = 0L
    private val sounding = MutableStateFlow(false)

    @Volatile
    private var running = true
    private var released = false
    private val playing: Thread

    /** Whether the bot's voice is coming out right now. */
    val audible: StateFlow<Boolean> = sounding.asStateFlow()

    init {
        val smallest = AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
        track = AudioTrack.Builder()
            .setAudioAttributes(attributes)
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(rate)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build(),
            )
            // What the track holds is what evens out the pieces' uneven
            // arrival, and also what is heard late: a tenth of a second.
            .setBufferSizeInBytes(maxOf(smallest, rate * 2 * BUFFERED_MILLIS / 1000))
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        playing = thread(name = "call-speaker") {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            try {
                track.play()
                while (running) {
                    val piece = queue.poll(SETTLE_MILLIS, TimeUnit.MILLISECONDS)
                    if (piece == null) settle() else write(piece)
                }
            } finally {
                synchronized(lock) {
                    released = true
                    track.release()
                }
            }
        }
    }

    fun play(piece: ByteArray) {
        queue.put(piece)
    }

    /** Stops the voice at once and drops what was waiting to be played. */
    fun hush() {
        synchronized(lock) {
            hushes++
            written = 0
            queue.clear()
            // Emptying a track only works while it is paused, and it wakes
            // a write that is waiting for room.
            track.pause()
            track.flush()
            track.play()
        }
    }

    fun stop() {
        running = false
        synchronized(lock) {
            // Wakes a write that is waiting for room, so that the thread sees it is over.
            if (!released) {
                track.pause()
                track.flush()
            }
        }
        playing.join()
    }

    private fun write(piece: ByteArray) {
        val hushed = synchronized(lock) { hushes }
        sounding.value = true
        var at = 0
        while (at < piece.size && running) {
            // A stretch at a time, so that how loud it is can be told as it is heard.
            val stretch = minOf(piece.size - at, rate * 2 * LEVEL_MILLIS / 1000)
            val count = track.write(piece, at, stretch)
            if (count < 0) return
            onLevel(loudness(piece, at, count))
            synchronized(lock) {
                // Hushed while it waited: the rest of the piece belongs to what was cut off.
                if (hushes != hushed) return
                written += count / 2
            }
            at += count
        }
    }

    /** With nothing left to hand over, waits out what the track still holds and then reports silence. */
    private fun settle() {
        synchronized(lock) {
            if (written == 0L) {
                sounding.value = false
                return
            }
            // A track starts only once it holds a certain amount; a reply
            // shorter than that is topped up with silence to be heard at all.
            val missing = (track.bufferSizeInFrames - written).toInt()
            if (missing > 0) {
                val added = track.write(ByteArray(missing * 2), 0, missing * 2, AudioTrack.WRITE_NON_BLOCKING)
                if (added > 0) written += added / 2
            }
            // The position is a 32-bit counter read as a signed number.
            val played = track.playbackHeadPosition.toLong() and 0xFFFF_FFFFL
            if (played >= written) sounding.value = false
        }
    }

    private companion object {
        const val BUFFERED_MILLIS = 100
        const val SETTLE_MILLIS = 20L
        const val LEVEL_MILLIS = 20

        /** The loudness of [count] bytes of little-endian 16-bit samples in [piece], from [from] on. */
        fun loudness(piece: ByteArray, from: Int, count: Int): Float {
            var squares = 0.0
            for (at in from until from + count - 1 step 2) {
                val sample = piece[at].toUByte().toInt() or (piece[at + 1].toInt() shl 8)
                squares += sample.toDouble() * sample
            }
            return loudness(squares, count / 2)
        }
    }
}
