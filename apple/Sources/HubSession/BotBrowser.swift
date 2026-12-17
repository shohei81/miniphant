import CoreGraphics
import Foundation
import ImageIO
import MphantFFI
import Observation

/// A bot's browser as this device shows it: the latest picture and the page in
/// it, and whether the user has the browser. One per connection, made by
/// `HubSession.browser(for:)`.
@MainActor
@Observable
public final class BotBrowser {
    public enum Phase: Equatable {
        /// Asked for; no picture yet.
        case waiting
        case showing
        /// No pictures come: it is not open, it closed, or the connection
        /// was lost.
        case closed
    }

    public let bot: String
    public private(set) var phase = Phase.closed
    /// The latest picture, and what it shows.
    public private(set) var image: CGImage?
    public private(set) var frame: BrowserFrame?
    /// True from taking the browser over until handing it back; the hub
    /// takes it back by itself when the connection ends.
    public var held = false
    /// Text an input method is composing, before it goes to the page.
    public var composing = ""
    /// Why the last thing done with the browser failed, in the hub's words.
    public var failure: String?

    /// Confirms a picture to the hub, so the next one comes; set by
    /// `HubSession.watch(_:)`.
    @ObservationIgnored public var confirm: ((UInt64) -> Void)?
    /// Puts one input into the browser; set by `HubSession`.
    @ObservationIgnored public var deliver: ((BrowserInput) async throws -> Void)?
    /// The picture last confirmed, so each is confirmed once.
    @ObservationIgnored private var confirmed: UInt64?
    /// Input not yet sent, in order; one is on its way at a time.
    @ObservationIgnored private var queue: [BrowserInput] = []
    @ObservationIgnored private var sending = false

    public init(bot: String) {
        self.bot = bot
    }

    /// The picture `seq` is on screen: the hub may send the next.
    public func drawn(_ seq: UInt64) {
        guard confirmed != seq else { return }
        confirmed = seq
        confirm?(seq)
    }

    /// Puts what the user does into the browser, in the order done. Moves
    /// and wheel turns that pile up behind a slow hub are merged, so the
    /// page follows the pointer rather than its history.
    public func send(_ input: BrowserInput) {
        guard held else { return }
        switch (queue.last, input) {
        case (.pointer(.move, _, _, let before, _)?, .pointer(.move, _, _, let button, _))
        where before == button:
            queue[queue.count - 1] = input
        case (.wheel(_, _, let dx0, let dy0)?, .wheel(let x, let y, let dx, let dy)):
            queue[queue.count - 1] = .wheel(x: x, y: y, dx: dx0 + dx, dy: dy0 + dy)
        default:
            queue.append(input)
        }
        guard !sending else { return }
        sending = true
        Task {
            while held, !queue.isEmpty, let deliver {
                let next = queue.removeFirst()
                do {
                    try await deliver(next)
                    failure = nil
                } catch {
                    // What was meant after a refused input would land
                    // somewhere else than meant.
                    queue = []
                    failure = error.userMessage
                }
            }
            queue = []
            sending = false
        }
    }

    /// Pictures were asked for.
    public func waitForPictures() {
        phase = image == nil ? .waiting : .showing
        failure = nil
    }

    /// The browser is not open, so no pictures are asked for.
    public func notOpen() {
        phase = .closed
    }

    /// A new picture came.
    public func show(_ frame: BrowserFrame, _ image: CGImage) {
        self.frame = frame
        self.image = image
        phase = .showing
    }

    /// No more pictures come, and the hub has taken the browser back.
    public func close() {
        phase = .closed
        // What it showed is gone with it.
        image = nil
        frame = nil
        held = false
        composing = ""
        confirmed = nil
    }
}

/// A decoded picture handed from the client core's thread to the main actor;
/// nothing changes it after decoding.
struct Picture: @unchecked Sendable {
    let image: CGImage
}

/// Hears a watched browser on the client core's threads, decodes each
/// picture there, and replays them in order on the main actor.
final class BrowserEvents: BrowserListener {
    enum Event: Sendable {
        case frame(BrowserFrame, Picture)
        /// A picture that could not be decoded; confirmed all the same, so
        /// the next one comes.
        case skipped(UInt64)
        case closed
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func frame(frame: BrowserFrame, jpeg: Data) {
        guard let source = CGImageSourceCreateWithData(jpeg as CFData, nil),
            let image = CGImageSourceCreateImageAtIndex(
                source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
        else {
            post(.skipped(frame.seq))
            return
        }
        post(.frame(frame, Picture(image: image)))
    }

    func closed() {
        post(.closed)
    }

    private func post(_ event: Event) {
        // The same serial queue as the hub's other events, so a picture
        // never overtakes the closing that follows it.
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}
