import Foundation

/// One usage window of an engine, as the hub reports it.
public struct UsageMeter: Equatable, Sendable {
    public var minutes: UInt32
    public var models: String?
    public var usedPercent: UInt8
    public var resetsAt: UInt64?

    public init(minutes: UInt32, models: String? = nil, usedPercent: UInt8, resetsAt: UInt64? = nil)
    {
        self.minutes = minutes
        self.models = models
        self.usedPercent = usedPercent
        self.resetsAt = resetsAt
    }
}

/// How the lines read in the app's language.
public struct UsageWords: Sendable {
    /// A window of so many minutes, e.g. `5h` or `Week`; as it stands behind
    /// the models it counts when `alone` is false.
    var window: @Sendable (_ minutes: UInt32, _ alone: Bool) -> String
    var left: @Sendable (_ window: String, _ percent: UInt8) -> String
    var until: @Sendable (_ left: String, _ time: String) -> String

    public static let english = UsageWords(
        window: { minutes, alone in
            switch minutes {
            case 10_080: alone ? "Week" : "week"
            case 1_440: alone ? "Day" : "day"
            case let minutes where minutes % 60 == 0: "\(minutes / 60)h"
            case let minutes: "\(minutes)m"
            }
        },
        left: { window, percent in "\(window) \(percent)% left" },
        until: { left, time in "\(left) until \(time)" })

    public static let japanese = UsageWords(
        window: { minutes, _ in
            switch minutes {
            case 10_080: "週"
            case 1_440: "日"
            case let minutes where minutes % 60 == 0: "\(minutes / 60)時間"
            case let minutes: "\(minutes)分"
            }
        },
        left: { window, percent in "\(window) 残り\(percent)%" },
        until: { left, time in "\(left)（\(time)まで）" })
}

/// How much of the window is left below which the line says when it starts
/// over.
let nearlyGone: UInt8 = 20

/// The engine's name as people know it: `claude` is Claude.
public func usageEngineName(_ engine: String) -> String {
    switch engine {
    case "claude": "Claude"
    case "codex": "Codex"
    default: engine.prefix(1).uppercased() + engine.dropFirst()
    }
}

/// A window's name: `5h`, `Week`, or the models it alone counts with its
/// length, e.g. `Opus week`.
public func usageWindowName(_ meter: UsageMeter, words: UsageWords = .english) -> String {
    guard let models = meter.models else { return words.window(meter.minutes, true) }
    return "\(models) \(words.window(meter.minutes, false))"
}

/// What is left of each window, e.g. `5h 24% left · Week 72% left`. A window
/// nearly gone says when it starts over, in `time`'s words.
public func usageLine(
    _ meters: [UsageMeter], words: UsageWords = .english, time: (Date) -> String
) -> String {
    meters.map { meter in
        let left = 100 - min(meter.usedPercent, 100)
        let text = words.left(usageWindowName(meter, words: words), left)
        guard left <= nearlyGone, let at = meter.resetsAt else { return text }
        return words.until(text, time(Date(timeIntervalSince1970: TimeInterval(at))))
    }
    .joined(separator: " · ")
}
