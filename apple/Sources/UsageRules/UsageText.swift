import Foundation

/// How what is left of a quota, and what is paid by use, reads in the app's
/// language. What counts, and in which order, the client core says.
public struct UsageText: Equatable, Sendable {
    public let japanese: Bool

    public init(japanese: Bool = false) { self.japanese = japanese }

    /// Numbers older than this, in seconds, are drawn quietly, with their age.
    public static let old: UInt64 = 2 * 60 * 60

    private func t(_ english: String, _ japanese: String) -> String {
        self.japanese ? japanese : english
    }

    // MARK: - Windows

    /// A window's name: `5h`, `Week`, or the models it alone counts with its
    /// length, e.g. `Opus week`.
    public func window(minutes: UInt32, models: String? = nil) -> String {
        let length =
            switch minutes {
            case 40_320...44_640: t(models == nil ? "Month" : "month", "月")
            case 10_080: t(models == nil ? "Week" : "week", "週")
            case 1_440: t(models == nil ? "Day" : "day", "日")
            case let minutes where minutes % 60 == 0: t("\(minutes / 60)h", "\(minutes / 60)時間")
            default: t("\(minutes)m", "\(minutes)分")
            }
        return models.map { "\($0) \(length)" } ?? length
    }

    /// `72 % left`.
    public func left(_ percent: UInt8) -> String { t("\(percent) % left", "残り\(percent)%") }

    /// `starts over 14:05`, with the day when that is not today.
    public func startsOver(
        _ date: Date, now: Date = Date(), calendar: Calendar = .current
    ) -> String {
        var style =
            calendar.isDate(date, inSameDayAs: now)
            ? Date.FormatStyle.dateTime.hour().minute()
            : Date.FormatStyle.dateTime.weekday().day().month().hour().minute()
        style.timeZone = calendar.timeZone
        let at = date.formatted(style.locale(Locale(identifier: t("en_US", "ja_JP"))))
        return t("starts over \(at)", "\(at)にリセット")
    }

    /// `5h: 72 % left, starts over 14:05`, with what is known of that.
    public func left(of window: String, percent: UInt8, startsOver: String? = nil) -> String {
        "\(window): \(left(percent))" + (startsOver.map { t(", \($0)", "（\($0)）") } ?? "")
    }

    // MARK: - Money

    /// Paid on top of the plan: `Extra usage $12.40 of $50`.
    public func extraUsage(_ used: Double, of limit: Double?, unit: String) -> String {
        let used = amount(used, unit)
        guard let limit else { return t("Extra usage \(used)", "追加利用 \(used)") }
        let most = amount(limit, unit)
        return t("Extra usage \(used) of \(most)", "追加利用 \(used) / \(most)")
    }

    /// Bought beforehand: `Credits 1,234 left`.
    public func credits(_ left: Double, unit: String) -> String {
        let left = amount(left, unit)
        return t("Credits \(left) left", "クレジット 残り\(left)")
    }

    /// `$12.40`, `$50`, `1,234`; a currency without a sign here has its code
    /// behind it.
    func amount(_ amount: Double, _ unit: String) -> String {
        let (sign, places, code) =
            switch unit {
            case "credits": ("", 0, "")
            case "USD": ("$", 2, "")
            case "EUR": ("€", 2, "")
            case "GBP": ("£", 2, "")
            case "JPY": ("¥", 0, "")
            default: ("", 2, " \(unit)")
            }
        var text = Self.number(max(0, amount), places: places)
        if text.hasSuffix(".00") { text.removeLast(3) }
        return sign + text + code
    }

    private static func number(_ number: Double, places: Int) -> String {
        number.formatted(
            .number.precision(.fractionLength(places)).locale(Locale(identifier: "en_US"))
                .grouping(.automatic))
    }

    // MARK: - Paid by key

    /// The money, or the tokens where nothing has a price; `nil` for nothing.
    public func sum(cost: Double?, tokens: UInt64) -> String? {
        cost.map { amount($0, "USD") } ?? (tokens > 0 ? self.tokens(tokens) : nil)
    }

    /// `Anthropic API · $3.20 today · $41 this month`; `nil` when there is
    /// nothing of either.
    public func spent(_ name: String, today: String?, month: String?) -> String? {
        let sums = [
            today.map { t("\($0) today", "今日 \($0)") },
            month.map { t("\($0) this month", "今月 \($0)") },
        ].compactMap { $0 }
        return sums.isEmpty ? nil : ([name] + sums).joined(separator: " · ")
    }

    /// Where the money comes from.
    public var estimate: String {
        t(
            "Counted by the agents from list prices; the bill may differ",
            "エージェントが定価から計算した目安です。請求額とは異なることがあります")
    }

    /// The money is only a part.
    public func unpriced(_ tokens: UInt64) -> String {
        t(
            "\(self.tokens(tokens)) have no price and are not in it",
            "価格のわからない\(self.tokens(tokens))は含みません")
    }

    /// `1.2M tokens`.
    func tokens(_ count: UInt64) -> String {
        t("\(short(count)) tokens", "\(short(count))トークン")
    }

    /// `1.2M`.
    public func short(_ count: UInt64) -> String {
        let units: [(size: UInt64, sign: String)] =
            japanese
            ? [(100_000_000, "億"), (10_000, "万")]
            : [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")]
        guard let unit = units.first(where: { count >= $0.size }) else { return "\(count)" }
        let number = Double(count) / Double(unit.size)
        // One digit behind the point while there is one before it.
        var short = Self.number(number, places: number < 10 ? 1 : 0)
        if short.hasSuffix(".0") { short.removeLast(2) }
        return short + unit.sign
    }

    // MARK: - Who read it

    /// `Claude Code on studio`.
    public func who(_ harness: String, on machine: String?) -> String {
        let harness =
            switch harness {
            case "claude": "Claude Code"
            case "codex": "Codex"
            case "omp": "Oh My Pi"
            case "pi": "Pi"
            case "opencode": "OpenCode"
            default: harness
            }
        return machine.map { t("\(harness) on \($0)", "\($0)の\(harness)") } ?? harness
    }

    /// Who read a quota last, and who else spends it.
    public func read(_ ago: String, by reader: String, also others: [String]) -> String {
        t("Read \(ago) by \(reader)", "\(ago)、\(reader)が確認")
            + (others.isEmpty
                ? ""
                : t(
                    ". Also: \(others.joined(separator: ", "))",
                    "。ほかに: \(others.joined(separator: "、"))"))
    }

    /// `3 min ago`, short enough to stand beside the numbers.
    public func ago(_ seconds: UInt64) -> String {
        switch seconds {
        case ..<60: t("just now", "たった今")
        case ..<3600: t("\(seconds / 60) min ago", "\(seconds / 60)分前")
        case ..<86400: t("\(seconds / 3600) h ago", "\(seconds / 3600)時間前")
        default: t("\(seconds / 86400) d ago", "\(seconds / 86400)日前")
        }
    }
}
