import Foundation
import HubSession
import MphantFFI
import Observation

/// A voice call with a bot. The hub connects this Mac's microphone and
/// speaker to a speech-to-speech model; the app carries sound both ways
/// and shows what the hub writes into the bot's chat. Who is speaking, and
/// when the bot is talked over, is the model's business.
@MainActor
@Observable
final class Call {
    enum Phase: Equatable {
        case connecting
        case live
        /// Over, with the reason to show until the panel is closed.
        case ended(CallObstacle)
    }

    /// What the call is doing, as the panel names it.
    enum Activity {
        case connecting, listening, speaking, working, muted, ended
    }

    let machine: HubSession
    let ref: BotRef
    private(set) var phase = Phase.connecting
    /// While true the microphone's sound is not sent.
    private(set) var muted = false
    /// True while the bot's voice is coming out of the speaker.
    private(set) var speaking = false
    /// How loud the call was over its last moments, oldest first, 0 to 1.
    private(set) var levels = [Double](repeating: 0, count: 6)
    /// When sound began to flow; the call's length is counted from here.
    private(set) var startedAt: Date?
    /// The conversation's last message when the call began; what the call
    /// shows, and what the hub writes about it, comes after it.
    private(set) var since: UInt64 = 0
    @ObservationIgnored private var meter: Task<Void, Never>?

    @ObservationIgnored private var audio: CallAudio?
    /// True while the hub has a call open for this device.
    @ObservationIgnored private var placed = false
    /// True once the call is over on this side, whatever is still under way.
    @ObservationIgnored private var closed = false

    init(machine: HubSession, ref: BotRef) {
        self.machine = machine
        self.ref = ref
    }

    var activity: Activity {
        switch phase {
        case .connecting: .connecting
        case .ended: .ended
        case .live where speaking: .speaking
        case .live where isWorking: .working
        case .live: muted ? .muted : .listening
        }
    }

    /// The call's part of the bot's conversation.
    private var spoken: ArraySlice<ChatMessage> {
        let messages = machine.chat(for: ref.bot).messages
        return messages[(messages.firstIndex { $0.seq > since } ?? messages.endIndex)...]
    }

    /// A tool is running, or the bot's engine has work from the call.
    private var isWorking: Bool {
        machine.bot(named: ref.bot)?.busy == true
            || spoken.contains { $0.role == .action && !$0.done }
    }

    /// Asks for the microphone if needed, has the hub place the call, and
    /// opens the sound in both directions.
    func start() async {
        do {
            if let obstacle = await CallPermission.microphone() { throw obstacle }
            guard !closed else { return }
            since = machine.chat(for: ref.bot).messages.last?.seq ?? 0
            let audio = CallAudio { [weak self] playing in
                Task { @MainActor in self?.speaking = playing }
            }
            // The bot may speak first, so its voice has somewhere to go
            // before the hub is asked.
            self.audio = audio
            let send = try await machine.startCall(with: ref.bot, audio: audio)
            placed = true
            guard !closed else {
                hangUp()
                return
            }
            try audio.start(send: send)
            audio.isMuted = muted
            phase = .live
            startedAt = Date()
            followLevel(of: audio)
        } catch {
            guard !closed else { return }
            closed = true
            hangUp()
            phase = .ended(error as? CallObstacle ?? CallObstacle(message: error.userMessage))
        }
    }

    /// Hangs up.
    func end() {
        closed = true
        hangUp()
    }

    /// The call is over without this side having ended it; the panel keeps
    /// showing why until it is closed.
    func finish(_ reason: String) {
        guard !closed else { return }
        closed = true
        // The hub has let go of the call already.
        placed = false
        hangUp()
        phase = .ended(CallObstacle(message: reason))
    }

    /// The hub ended the call. A reason that is a sentence of its own says
    /// what went wrong; anything else is a few words about an ordinary end.
    func finish(hubReason reason: String?) {
        guard let reason else { return finish("The call ended.") }
        finish(reason.hasSuffix(".") ? reason : "The call ended: \(reason).")
    }

    /// The problem message the hub wrote into the conversation about why
    /// this call was not placed or ended, once it has arrived. The sentence
    /// is shown there, with what can be done about it.
    var problem: ChatMessage? {
        guard case .ended(let obstacle) = phase else { return nil }
        return machine.chat(for: ref.bot).messages.last {
            $0.seq > since && $0.problem?.voice == true && $0.text == obstacle.message
        }
    }

    func toggleMute() {
        muted.toggle()
        audio?.isMuted = muted
    }

    /// Reads how loud the call is a dozen times a second while it lasts.
    private func followLevel(of audio: CallAudio) {
        meter = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(80))
                guard let self, !Task.isCancelled else { return }
                let levels = Array(self.levels.dropFirst()) + [audio.takeLevel()]
                if levels != self.levels { self.levels = levels }
            }
        }
    }

    private func hangUp() {
        audio?.stop()
        meter?.cancel()
        meter = nil
        levels = levels.map { _ in 0 }
        audio = nil
        speaking = false
        machine.releaseCallAudio()
        guard placed else { return }
        placed = false
        Task {
            // Nothing to tell the user if this fails: the hub ends a call
            // with its connection anyway.
            try? await machine.endCall()
        }
    }
}
