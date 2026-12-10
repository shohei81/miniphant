import AVFoundation
import MphantFFI

/// Why a call cannot start or go on, in words for the call panel.
struct CallObstacle: Error, Equatable {
    let message: String
    /// The pane of System Settings where the user can change it, if any.
    var settings: URL?
}

extension CallObstacle: LocalizedError {
    var errorDescription: String? { message }
}

/// The permission a call needs. Asked for when the first call starts, so
/// the system's prompt appears next to what it is for.
enum CallPermission {
    static func microphone() async -> CallObstacle? {
        guard AVCaptureDevice.default(for: .audio) != nil else {
            return CallObstacle(message: "This Mac has no microphone to hear you with.")
        }
        let refused = CallObstacle(
            message:
                "Miniphant may not use the microphone, so the bot cannot hear you. Allow it in System Settings, then call again.",
            settings: URL(
                string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            ))
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: return nil
        case .notDetermined: return await AVCaptureDevice.requestAccess(for: .audio) ? nil : refused
        default: return refused
        }
    }
}

/// The sound of a call in both directions, through one engine: macOS can
/// only take the speaker's sound out of what the microphone hears when both
/// run through the same voice-processing unit. Without that the bot would
/// hear itself and take its own voice for the user cutting in.
///
/// The hub's side of a call is mono 16-bit audio at `callSampleRate()`.
final class CallAudio: @unchecked Sendable {
    private static let rate = Double(callSampleRate())
    private static let wire = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: rate, channels: 1, interleaved: true)!
    private static let playable = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1)!
    /// The microphone's sound goes out in pieces of 20 ms.
    private static let pieceFrames = Int(rate * 0.02)
    /// Playing starts once this much has arrived, so that pieces arriving
    /// unevenly do not come out with gaps.
    private static let lead = 0.08

    /// Runs when the bot's voice starts or stops coming out of the speaker.
    private let onPlaying: @Sendable (Bool) -> Void
    private let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private let muted = Guarded(false)
    /// The mean power of the loudest piece of sound, either way, since the
    /// level was last asked for.
    private let loudest = Guarded<Float>(0)

    // Only touched where the microphone delivers.
    private var resampler: AVAudioConverter?
    /// Samples heard that do not fill a piece yet.
    private var outgoing: [Int16] = []

    private enum State {
        /// Not started yet: what arrives is kept.
        case waiting
        case running
        case stopped
    }

    // Only touched on `queue`.
    private let queue = DispatchQueue(
        label: "dev.miniphant.call-audio", autoreleaseFrequency: .workItem)
    private var state = State.waiting
    /// What arrived while nothing was playing, kept until there is enough.
    private var held: [Data] = []
    private var heldFrames = 0
    /// Frames handed to the player that have not come out yet.
    private var unplayed = 0
    /// Changes whenever what was queued is dropped, so its late callbacks stop counting.
    private var generation = 0

    init(onPlaying: @escaping @Sendable (Bool) -> Void) {
        self.onPlaying = onPlaying
    }

    /// How loud the call was since this was last asked, from 0 to 1:
    /// whichever is louder of what the microphone heard and what the bot said.
    func takeLevel() -> Double {
        let power = loudest.withLock { value in
            defer { value = 0 }
            return value
        }
        guard power > 0 else { return 0 }
        // Speech sits between about -50 and -10 dB.
        let decibels = 10 * log10(Double(power))
        return min(max((decibels + 50) / 40, 0), 1)
    }

    private func measure(_ buffer: AVAudioPCMBuffer) {
        guard buffer.frameLength > 0, let samples = buffer.floatChannelData?[0] else { return }
        var sum: Float = 0
        for frame in 0..<Int(buffer.frameLength) {
            sum += samples[frame] * samples[frame]
        }
        let power = sum / Float(buffer.frameLength)
        loudest.withLock { $0 = max($0, power) }
    }

    var isMuted: Bool {
        get { muted.withLock { $0 } }
        set { muted.withLock { $0 = newValue } }
    }

    /// Opens the microphone and the speaker. `send` runs on an audio thread
    /// with each piece the microphone heard.
    func start(send: @escaping @Sendable (Data) -> Void) throws {
        let input = engine.inputNode
        // Before anything is connected: this replaces the engine's input and
        // output with the voice-processing unit.
        try input.setVoiceProcessingEnabled(true)
        // Voice processing would otherwise turn everything else on the Mac
        // far down for the length of the call.
        input.voiceProcessingOtherAudioDuckingConfiguration = .init(
            enableAdvancedDucking: false, duckingLevel: .min)
        let heard = input.outputFormat(forBus: 0)
        guard heard.sampleRate > 0, heard.channelCount > 0 else {
            throw CallObstacle(message: "The microphone is not delivering sound.")
        }
        engine.attach(player)
        engine.connect(player, to: engine.mainMixerNode, format: Self.playable)
        input.installTap(
            onBus: 0, bufferSize: AVAudioFrameCount(heard.sampleRate * 0.02), format: heard
        ) { [weak self] buffer, _ in
            // Nothing promises a pool on the thread a tap runs on, and a
            // call lasts long.
            autoreleasepool { self?.capture(buffer, send: send) }
        }
        // The bot's voice is measured where it is played, so the level shown
        // is the sound of this moment and not of what is still queued.
        player.installTap(onBus: 0, bufferSize: 1024, format: nil) { [weak self] buffer, _ in
            self?.measure(buffer)
        }
        engine.prepare()
        try engine.start()
        player.play()
        queue.sync {
            state = .running
            release()
        }
    }

    func stop() {
        let wasRunning = queue.sync {
            defer { state = .stopped }
            drop()
            return state == .running
        }
        // An engine that never ran has no microphone to give back.
        guard wasRunning else { return }
        engine.inputNode.removeTap(onBus: 0)
        player.removeTap(onBus: 0)
        player.stop()
        engine.stop()
    }

    /// Queues the next piece of the bot's voice.
    func play(_ audio: Data) {
        queue.async { [self] in
            guard state != .stopped, audio.count >= MemoryLayout<Int16>.size else { return }
            if unplayed > 0 {
                schedule(audio)
                return
            }
            held.append(audio)
            heldFrames += audio.count / MemoryLayout<Int16>.size
            guard state == .running else { return }
            if Double(heldFrames) >= Self.lead * Self.rate {
                release()
            } else if held.count == 1 {
                // A reply shorter than the lead must still come out.
                let generation = generation
                queue.asyncAfter(deadline: .now() + Self.lead) { [self] in
                    if generation == self.generation, state == .running { release() }
                }
            }
        }
    }

    /// The user spoke over the bot: what was queued is not played.
    func flush() {
        queue.async { [self] in
            let wasRunning = state == .running
            drop()
            guard wasRunning else { return }
            player.stop()
            player.play()
        }
    }

    // MARK: - Speaker

    private func release() {
        let pieces = held
        held = []
        heldFrames = 0
        pieces.forEach(schedule)
    }

    private func schedule(_ audio: Data) {
        let frames = audio.count / MemoryLayout<Int16>.size
        guard
            let buffer = AVAudioPCMBuffer(
                pcmFormat: Self.playable, frameCapacity: AVAudioFrameCount(frames)),
            let samples = buffer.floatChannelData?[0]
        else { return }
        audio.withUnsafeBytes { bytes in
            for frame in 0..<frames {
                let sample = Int16(
                    littleEndian: bytes.loadUnaligned(
                        fromByteOffset: frame * MemoryLayout<Int16>.size, as: Int16.self))
                samples[frame] = Float(sample) / 32768
            }
        }
        buffer.frameLength = AVAudioFrameCount(frames)
        if unplayed == 0 { onPlaying(true) }
        unplayed += frames
        let generation = generation
        player.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            guard let self else { return }
            queue.async { self.played(frames, of: generation) }
        }
    }

    private func played(_ frames: Int, of generation: Int) {
        guard generation == self.generation else { return }
        unplayed -= frames
        if unplayed == 0 { onPlaying(false) }
    }

    private func drop() {
        generation += 1
        held = []
        heldFrames = 0
        if unplayed > 0 {
            unplayed = 0
            onPlaying(false)
        }
    }

    // MARK: - Microphone

    private func capture(_ buffer: AVAudioPCMBuffer, send: (Data) -> Void) {
        guard !isMuted, buffer.frameLength > 0, let channels = buffer.floatChannelData else {
            return
        }
        measure(buffer)
        let heardRate = buffer.format.sampleRate
        if resampler?.inputFormat.sampleRate != heardRate,
            let mono = AVAudioFormat(standardFormatWithSampleRate: heardRate, channels: 1)
        {
            resampler = AVAudioConverter(from: mono, to: Self.wire)
        }
        let capacity =
            AVAudioFrameCount((Double(buffer.frameLength) * Self.rate / heardRate).rounded(.up))
            + 16
        guard let resampler,
            let first = AVAudioPCMBuffer(
                pcmFormat: resampler.inputFormat, frameCapacity: buffer.frameLength),
            let samples = first.floatChannelData?[0],
            let output = AVAudioPCMBuffer(pcmFormat: Self.wire, frameCapacity: capacity)
        else { return }
        // Voice processing may deliver several channels; the first is the
        // processed voice.
        samples.update(from: channels[0], count: Int(buffer.frameLength))
        first.frameLength = buffer.frameLength
        // The converter asks for input until it has enough; this buffer is
        // all there is for now. It keeps what it needs between calls, so the
        // pieces join without a seam.
        nonisolated(unsafe) var pending: AVAudioPCMBuffer? = first
        var error: NSError?
        resampler.convert(to: output, error: &error) { _, status in
            status.pointee = pending == nil ? .noDataNow : .haveData
            defer { pending = nil }
            return pending
        }
        guard error == nil, let converted = output.int16ChannelData?[0] else { return }
        outgoing.append(
            contentsOf: UnsafeBufferPointer(start: converted, count: Int(output.frameLength)))
        var sent = 0
        while outgoing.count - sent >= Self.pieceFrames {
            // Every Mac is little-endian, as the hub wants the samples.
            outgoing[sent..<sent + Self.pieceFrames].withUnsafeBytes { send(Data($0)) }
            sent += Self.pieceFrames
        }
        outgoing.removeFirst(sent)
    }
}

/// A value shared between threads.
final class Guarded<Value>: @unchecked Sendable {
    private var value: Value
    private let lock = NSLock()

    init(_ value: Value) {
        self.value = value
    }

    func withLock<Result>(_ body: (inout Value) throws -> Result) rethrows -> Result {
        lock.lock()
        defer { lock.unlock() }
        return try body(&value)
    }
}
