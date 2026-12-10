package dev.miniphant.app.call

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import kotlinx.coroutines.delay

/** What happened to the phone's audio while a call had it. */
enum class AudioTurn {
    /** Something that will give it back took it: a phone call, a navigation prompt. */
    Borrowed,
    Returned,

    /** Another app took it to keep, e.g. to play music. */
    Lost,
}

/**
 * The phone's side of a call's sound: the audio focus, the routing between
 * speaker, earpiece and headset, and keeping the processor awake while the
 * screen is off. Used from the main thread.
 */
class CallAudio(
    context: Context,
    private val onTurn: (AudioTurn) -> Unit,
    /** A headset was connected, or the one in use went away, and the sound should follow. */
    private val onSpeaker: (Boolean) -> Unit,
) {
    private val manager = context.getSystemService(AudioManager::class.java)
    private val power = context.getSystemService(PowerManager::class.java)
    private val main = Handler(Looper.getMainLooper())

    /** What the bot's voice is to the system: the other end of a conversation, routed and echo-cancelled as one. */
    val attributes: AudioAttributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()

    private val devices = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<AudioDeviceInfo>) {
            if (added.any { it.isSink && it.type in HEADSETS }) onSpeaker(false)
        }

        override fun onAudioDevicesRemoved(removed: Array<AudioDeviceInfo>) {
            if (removed.any { it.isSink && it.type in HEADSETS } && headset == null) onSpeaker(true)
        }
    }

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(attributes)
        .setOnAudioFocusChangeListener(
            { change ->
                when (change) {
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> onTurn(AudioTurn.Borrowed)
                    AudioManager.AUDIOFOCUS_GAIN -> onTurn(AudioTurn.Returned)
                    AudioManager.AUDIOFOCUS_LOSS -> onTurn(AudioTurn.Lost)
                    // A short sound over the call: the system turns the call down for it by itself.
                    else -> {}
                }
            },
            main,
        )
        .build()

    // Renewed for as long as the call runs instead of held without limit, so
    // that a call that somehow never ends cannot keep the phone awake.
    private val awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "miniphant:call")
        .apply { setReferenceCounted(false) }

    /** Turns the screen off while the phone is at the ear, so that the cheek does not end the call. */
    private val atEar =
        if (power.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK)) {
            power.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "miniphant:ear")
                .apply { setReferenceCounted(false) }
        } else {
            null
        }

    /** A headset, wired or not, that is connected right now. */
    private val headset: AudioDeviceInfo?
        get() = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).find { it.type in HEADSETS }

    private val earpiece: Boolean
        get() = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
            .any { it.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE }

    /** Whether the sound can go anywhere but the speaker; a tablet without a headset has no choice. */
    val quietChoice: Boolean get() = earpiece || headset != null

    /** Where a call starts out: in the headset when there is one, aloud otherwise. */
    val speakerFirst: Boolean get() = headset == null

    /** Takes the audio focus for the call. False when the system does not give it, as during a phone call. */
    fun take(): Boolean = manager.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED

    /** Starts following headsets as they come and go; [release] stops it. */
    fun follow() = manager.registerAudioDeviceCallback(devices, main)

    /**
     * Sends the bot's voice to the speaker, or else to the headset if one is
     * connected and to the earpiece if none is. Also what to call when the
     * audio comes back from whoever borrowed it, as they have set their own.
     */
    fun route(speaker: Boolean) {
        manager.mode = AudioManager.MODE_IN_COMMUNICATION
        val headset = headset
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val wanted = if (speaker) AudioDeviceInfo.TYPE_BUILTIN_SPEAKER else headset?.type
            val device = manager.availableCommunicationDevices.find { it.type == wanted }
            if (device != null) manager.setCommunicationDevice(device) else manager.clearCommunicationDevice()
        } else {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = speaker
        }
        if (!speaker && headset == null) atEar?.acquire(AT_EAR_MILLIS) else atEar?.release()
    }

    /** Keeps the processor running through a call with the screen off. Runs until cancelled. */
    suspend fun stayAwake(): Nothing {
        while (true) {
            awake.acquire(2 * RENEWAL_MILLIS)
            delay(RENEWAL_MILLIS)
        }
    }

    fun release() {
        manager.unregisterAudioDeviceCallback(devices)
        awake.release()
        atEar?.release()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            manager.clearCommunicationDevice()
        } else {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = false
        }
        manager.mode = AudioManager.MODE_NORMAL
        manager.abandonAudioFocusRequest(focus)
    }

    private companion object {
        const val RENEWAL_MILLIS = 30_000L

        /** No call at the ear lasts this long; the lock is given back when the call ends. */
        const val AT_EAR_MILLIS = 4 * 60 * 60 * 1000L

        // The kinds newer than this app's oldest Android are never reported there.
        @SuppressLint("InlinedApi")
        val HEADSETS = setOf(
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_HEARING_AID,
        )
    }
}
