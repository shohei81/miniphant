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
public func usageWindowName(_ meter: UsageMeter) -> String {
    let length: String
    switch meter.minutes {
    case 10_080: length = "week"
    case 1_440: length = "day"
    case let minutes where minutes % 60 == 0: length = "\(minutes / 60)h"
    case let minutes: length = "\(minutes)m"
    }
    guard let models = meter.models else {
        return length.prefix(1).uppercased() + length.dropFirst()
    }
    return "\(models) \(length)"
}

/// What is left of each window, e.g. `5h 24% left · Week 72% left`. A window
/// nearly gone says when it starts over, in `time`'s words.
public func usageLine(_ meters: [UsageMeter], time: (Date) -> String) -> String {
    meters.map { meter in
        let left = 100 - min(meter.usedPercent, 100)
        let text = "\(usageWindowName(meter)) \(left)% left"
        guard left <= nearlyGone, let at = meter.resetsAt else { return text }
        return "\(text) until \(time(Date(timeIntervalSince1970: TimeInterval(at))))"
    }
    .joined(separator: " · ")
}
