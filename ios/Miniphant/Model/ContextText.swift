import Foundation
import MphantFFI

extension ContextUse {
    /// From 0 to 100; `nil` where nothing tells how many tokens there may be.
    var percent: Int? { contextPercent(context: self).map(Int.init) }

    /// So full that it is worth making shorter.
    var isNearlyFull: Bool { (percent ?? 0) >= 80 }

    /// `42 %`, or the tokens alone.
    var figure: String { percent.map { "\($0) %" } ?? Self.count(tokens) }

    /// `84k of 200k tokens`.
    var detail: String {
        guard let window else { return String(localized: "\(Self.count(tokens)) tokens") }
        return String(localized: "\(Self.count(tokens)) of \(Self.count(window)) tokens")
    }

    /// `950`, `84k`, `1.2M`.
    static func count(_ tokens: UInt64) -> String {
        if tokens < 1000 { return "\(tokens)" }
        let thousands = (tokens + 500) / 1000
        if thousands < 1000 { return "\(thousands)k" }
        let tenths = (tokens + 50_000) / 100_000
        return tenths % 10 == 0 ? "\(tenths / 10)M" : "\(tenths / 10).\(tenths % 10)M"
    }
}
