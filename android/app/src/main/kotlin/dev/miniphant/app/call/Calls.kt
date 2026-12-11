package dev.miniphant.app.call

import android.content.Context
import android.os.SystemClock
import dev.miniphant.app.BotKey
import dev.miniphant.app.CallLine
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.callSampleRate

enum class CallPhase {
    /** The machine is being asked to place the call. */
    Connecting,
    Listening,

    /** The bot's voice is coming out of the phone. */
    Speaking,

    /** The bot is doing something: a tool runs, or its engine has the task. */
    Working,
    Muted,

    /** Something else has the phone's audio for a moment. */
    Paused,

    /** Over for a reason the user has yet to read. */
    Ended,
}

/** A voice call with a bot as the call screen and the notification show it. */
data class CallState(
    val bot: BotKey,
    val phase: CallPhase,
    val muted: Boolean,
    /** The bot's voice comes from the speaker rather than the earpiece or a headset. */
    val speaker: Boolean,
    /** False where the speaker is the only place the sound can go. */
    val quietChoice: Boolean,
    /** The last thing the user said, as the machine wrote it down. */
    val heard: String,
    /** What the bot is saying, or said, in answer, as Markdown. */
    val reply: String,
    /** What went wrong last, or why the call is over. */
    val problem: String?,
    /** The message the machine wrote into the chat for [problem] once the call is over, when it wrote one. */
    val trouble: ChatMessage?,
    /** When the call was connected, on the clock that counts since the phone started; null until it is. */
    val since: Long?,
)

/** Whether this is a call with [bot] that is still going on. */
fun CallState?.isWith(bot: BotKey): Boolean = this != null && this.bot == bot && phase != CallPhase.Ended

/**
 * Voice calls with bots. A call connects the phone's microphone and speaker
 * to a speech-to-speech model through the machine: the phone records and
 * plays, and everything else, from noticing that the user speaks to the
 * bot's voice, happens there. What both said arrives in the bot's chat.
 *
 * At most one call runs at a time. It belongs to the process, so it goes on
 * while the app is in the background.
 */
class Calls(private val context: Context, private val hubs: HubRepository) : CallLine {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val state = MutableStateFlow<CallState?>(null)
    private var running: Job? = null

    /** The call there is, from its start to its end. Read on the client core's threads as well. */
    @Volatile
    private var live: Call? = null

    val current: StateFlow<CallState?> = state.asStateFlow()

    private val loudness = MutableStateFlow(0f)

    /**
     * How loud the call is right now, from 0 to 1: the bot while it speaks,
     * otherwise what the microphone passes on. Apart from [current] because
     * it changes many times a second.
     */
    val level: StateFlow<Float> = loudness.asStateFlow()

    init {
        hubs.callLine = this
    }

    /** Calls [bot], ending any other call. The microphone permission must have been granted. */
    fun start(bot: BotKey) {
        if (state.value.isWith(bot)) return
        val earlier = running
        val call = Call(bot)
        live = call
        state.value = call.shown()
        running = scope.launch {
            earlier?.cancelAndJoin()
            val reason = call.run()
            // Only a call that ended by itself has something left to say.
            state.value = call.shown().copy(phase = CallPhase.Ended, problem = reason, trouble = call.written(reason))
        }
    }

    /** Hangs up. */
    fun end() {
        running?.cancel()
        running = null
        live = null
        state.value = null
    }

    fun setMuted(muted: Boolean) {
        live?.setMuted(muted)
    }

    fun setSpeaker(speaker: Boolean) {
        live?.setSpeaker(speaker)
    }

    override fun audio(machineId: String, audio: ByteArray) {
        live?.takeIf { it.bot.machineId == machineId }?.hear(audio)
    }

    override fun interrupted(machineId: String) {
        live?.takeIf { it.bot.machineId == machineId }?.hush()
    }

    override fun ended(machineId: String, reason: String?) {
        live?.takeIf { it.bot.machineId == machineId }?.over(reason ?: context.getString(R.string.call_ended))
    }

    /** Everything that changes during one call. */
    private data class Signals(
        val connected: Boolean = false,
        val muted: Boolean = false,
        val paused: Boolean = false,
        val speaker: Boolean = true,
        val quietChoice: Boolean = false,
        /** The bot's voice is audible. */
        val speaking: Boolean = false,
        /** One of the bot's tools is running. */
        val acting: Boolean = false,
        /** The bot's engine has work, e.g. a task handed over from the call. */
        val busy: Boolean = false,
        val heard: String = "",
        val reply: String = "",
        val problem: String? = null,
        val since: Long? = null,
    ) {
        val phase: CallPhase
            get() = when {
                !connected -> CallPhase.Connecting
                paused -> CallPhase.Paused
                speaking -> CallPhase.Speaking
                acting || busy -> CallPhase.Working
                muted -> CallPhase.Muted
                else -> CallPhase.Listening
            }

        /** What the microphone hears is for the bot. */
        val open: Boolean get() = connected && !muted && !paused
    }

    private inner class Call(val bot: BotKey) {
        private val audio = CallAudio(context, ::turned, ::setSpeaker)
        private val signals = MutableStateFlow(Signals(speaker = audio.speakerFirst))
        private val rate = callSampleRate().toInt()
        private val microphone = Microphone(
            context,
            rate,
            send = { hubs.sendCallAudio(bot.machineId, it) },
            onLost = { over(context.getString(R.string.call_microphone_busy)) },
            onLevel = { if (!signals.value.speaking) loudness.value = it },
        )

        /** There from the moment the machine may send sound until the call is taken down. */
        @Volatile
        private var speaker: Speaker? = null

        /** Why the call cannot go on, once it cannot. */
        private val ending = Channel<String>(Channel.CONFLATED)

        /** The last message before the call; what the screen shows was said after it. */
        private var from = -1L

        fun shown(): CallState {
            val now = signals.value
            return CallState(
                bot, now.phase, now.muted, now.speaker, now.quietChoice, now.heard, now.reply, now.problem, null,
                now.since,
            )
        }

        /**
         * The problem message whose sentence [reason] is. A call the machine
         * refuses or gives up is explained in the bot's chat in the same
         * words, and that message says what helps.
         */
        fun written(reason: String): ChatMessage? =
            hubs.chats.value[bot]?.lastOrNull {
                it.role == ChatRole.PROBLEM && it.seq.toLong() > from && it.text == reason
            }

        fun setMuted(muted: Boolean) = change { it.copy(muted = muted) }

        fun setSpeaker(speaker: Boolean) {
            change { it.copy(speaker = speaker) }
            if (signals.value.connected) route()
        }

        /** Called on the client core's threads, like the two below. */
        fun hear(piece: ByteArray) {
            // While something else has the phone's audio, the bot talks to nobody.
            if (!signals.value.paused) speaker?.play(piece)
        }

        fun hush() {
            speaker?.hush()
        }

        fun over(reason: String) {
            ending.trySend(reason)
        }

        /** Runs the call. Returns why it ended, when it was not the user who ended it. */
        suspend fun run(): String {
            if (!audio.take()) return context.getString(R.string.call_audio_taken)
            try {
                audio.follow()
                route()
                return coroutineScope {
                    launch { signals.collect { state.value = shown() } }
                    launch { audio.stayAwake() }
                    hubs.loadChat(bot)
                    from = hubs.chats.value[bot]?.lastOrNull()?.seq?.toLong() ?: -1L
                    // The bot may speak first, so there has to be somewhere
                    // for its voice to go before the machine is asked.
                    val speaker = Speaker(rate, audio.attributes, onLevel = { loudness.value = it })
                    this@Call.speaker = speaker
                    hubs.startCall(bot)
                    microphone.start()
                    change { it.copy(connected = true, since = SystemClock.elapsedRealtime()) }
                    launch { speaker.audible.collect { audible -> change { it.copy(speaking = audible) } } }
                    launch { hubs.chats.collect { follow(it[bot].orEmpty()) } }
                    launch { hubs.machines.collect(::watch) }
                    val reason = ending.receive()
                    coroutineContext.cancelChildren()
                    reason
                }
            } catch (e: HubException) {
                return e.message.orEmpty()
            } catch (e: CallProblem) {
                return e.message.orEmpty()
            } finally {
                microphone.stop()
                speaker?.stop()
                loudness.value = 0f
                audio.release()
                // Whoever ended it, the machine is told, so that the model
                // stops listening. If the machine cannot be reached, the
                // call is over there as well.
                withContext(NonCancellable) {
                    try {
                        hubs.endCall(bot.machineId)
                    } catch (_: HubException) {
                    }
                }
            }
        }

        private fun turned(turn: AudioTurn) {
            when (turn) {
                AudioTurn.Borrowed -> {
                    change { it.copy(paused = true) }
                    speaker?.hush()
                }

                AudioTurn.Returned -> {
                    route()
                    change { it.copy(paused = false) }
                }

                AudioTurn.Lost -> over(context.getString(R.string.call_audio_lost))
            }
        }

        /** Shows the latest of what was said on the call, which the machine writes into the chat. */
        private fun follow(messages: List<ChatMessage>) {
            val said = messages.filter { it.seq.toLong() > from }
            val heard = said.lastOrNull { it.role == ChatRole.USER }
            val after = heard?.seq?.toLong() ?: from
            change { now ->
                now.copy(
                    heard = heard?.text.orEmpty(),
                    reply = said.lastOrNull { it.role == ChatRole.BOT && it.seq.toLong() > after }?.text.orEmpty(),
                    problem = said.lastOrNull { it.role == ChatRole.PROBLEM && it.seq.toLong() > after }?.text,
                    acting = said.any { it.role == ChatRole.ACTION && !it.done },
                )
            }
        }

        private fun watch(machines: List<MachineState>) {
            val machine = machines.find { it.id == bot.machineId }
            val definition = machine?.bots?.find { it.name == bot.name }
            // Unpaired, or removed from another device: there is nobody left to talk to.
            if (machine == null || (machine.bots != null && definition == null)) {
                over(context.getString(R.string.call_bot_gone))
            } else {
                change { it.copy(busy = definition?.busy == true) }
            }
        }

        private fun route() {
            audio.route(signals.value.speaker)
            change { it.copy(quietChoice = audio.quietChoice) }
        }

        private fun change(change: (Signals) -> Signals) {
            signals.update(change)
            microphone.open = signals.value.open
        }
    }
}
