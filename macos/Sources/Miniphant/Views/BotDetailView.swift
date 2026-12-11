import Foundation
import MphantFFI
import SwiftUI

/// One bot: its name, the ways to call it and to open its page, and below
/// that its conversation, or its page. Nothing here names its engine; the
/// page does, under More.
struct BotDetailView: View {
    let model: AppModel
    let machine: MachineConnection
    let ref: BotRef

    var body: some View {
        if let bot = machine.bot(named: ref.bot) {
            let onCall = model.call.map { $0.ref == ref && $0.isUp } ?? false
            let onPage = model.botPage == ref
            let onBrowser = model.botBrowser == ref
            VStack(spacing: 0) {
                PaneHeader(name: bot.title) {
                    IconButton(
                        symbol: "waveform", label: onCall ? "End call" : "Call", on: onCall
                    ) {
                        if onCall {
                            model.endCall()
                        } else {
                            model.startCall(ref)
                        }
                    }
                    .disabled(!machine.control || machine.state != .connected)
                    // While the bot's browser is open, and while it is on show.
                    if bot.browser || onBrowser {
                        IconButton(symbol: "macwindow", label: "Browser", on: onBrowser) {
                            model.botBrowser = onBrowser ? nil : ref
                        }
                    }
                    IconButton(symbol: "info.circle", label: "Bot page", on: onPage) {
                        model.botPage = onPage ? nil : ref
                    }
                    IconMenu(symbol: "ellipsis", label: "More") {
                        [
                            .item("Memory…") { model.memory = ref },
                            .item("Routines…") { model.routines = ref },
                            .item("Export…") { model.exportBot(ref) },
                            .separator,
                            .item("Edit bot…", enabled: machine.control) {
                                model.botSheet = .edit(ref)
                            },
                            .item("New conversation…", enabled: machine.control) {
                                model.resettingBot = ref
                            },
                            .separator,
                            .item("Remove bot…", enabled: machine.control) {
                                model.removingBot = ref
                            },
                        ]
                    }
                }
                if onPage {
                    BackToChat(model: model, bot: bot)
                    BotPageView(model: model, machine: machine, bot: bot)
                        .id(ref)
                } else if onBrowser {
                    BrowserView(model: model, machine: machine, bot: bot)
                        .id(ref)
                } else {
                    BotChatView(model: model, machine: machine, bot: bot)
                        // A fresh view per bot, so each gets its own draft and scroll position.
                        .id(ref)
                }
            }
        } else if machine.state == .connected {
            EmptyNote("This bot was removed")
        } else {
            ConnectingView(machine: machine)
        }
    }
}

/// The way from a bot's page or its browser back to its conversation: a
/// Back button at the top, Cmd-W, and Esc unless the page under it needs
/// that key.
struct BackToChat: View {
    let model: AppModel
    let bot: Bot
    /// False while Esc belongs to what is on show, e.g. a browser the user
    /// took over.
    var escape = true

    var body: some View {
        HStack(spacing: Space.x8) {
            Button(action: back) {
                Label("Back", systemImage: "chevron.backward")
            }
            .buttonStyle(.pill)
            .keyboardShortcut(escape ? KeyboardShortcut.cancelAction : nil)
            .help("Back to the conversation with \(bot.title)")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.x20)
        .padding(.bottom, Space.x8)
        // Cmd-W leads back rather than closing the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button("Back to the conversation", action: back)
                .keyboardShortcut("w")
                .opacity(0)
                .accessibilityHidden(true)
        }
    }

    private func back() {
        model.botPage = nil
        model.botBrowser = nil
    }
}

extension Bot {
    /// What answers for the bot: the engine, with the model when one is set.
    /// Shown on the bot's page only.
    var engineLabel: String {
        model.map { "\(engine) · \($0)" } ?? engine
    }

    /// A row's second line: what the bot does next by itself, e.g.
    /// "Morning at 08:00"; empty when nothing.
    var detail: String {
        let now = Date()
        let next = routines.compactMap { routine in
            routine.nextRun(after: now).map { (date: $0, routine: routine) }
        }
        .min { $0.date < $1.date }
        guard let next else { return "" }
        let name = next.routine.name.replacing("-", with: " ").capitalizedFirst
        if next.routine.at == nil {
            return "\(name) \(next.routine.when.lowercasedFirst)"
        }
        let calendar = Calendar.current
        let time = next.routine.at ?? ""
        if calendar.isDateInToday(next.date) { return "\(name) at \(time)" }
        if calendar.isDateInTomorrow(next.date) { return "\(name) tomorrow at \(time)" }
        let day = next.date.formatted(.dateTime.weekday(.wide))
        return "\(name) on \(day) at \(time)"
    }
}

extension Routine {
    /// When it runs, as people say it: "Weekdays at 08:00", "Every 30
    /// minutes", with its last day when it has one.
    var when: String {
        var text: String
        if let at {
            text = "\(Self.days(days)) at \(at)"
        } else if let every {
            text = Self.interval(every)
        } else {
            text = schedule
        }
        if let until { text += " until \(until)" }
        return text
    }

    /// The next time it runs after `date`, on this Mac's clock; `nil` once
    /// it has ended.
    func nextRun(after date: Date) -> Date? {
        let calendar = Calendar.current
        if let until, let last = Self.day(until),
            date > calendar.date(byAdding: .day, value: 1, to: last) ?? last
        {
            return nil
        }
        if let every {
            return Self.seconds(every).map { date.addingTimeInterval($0) }
        }
        guard let at, let clock = Self.clock(at) else { return nil }
        for offset in 0...7 {
            guard let day = calendar.date(byAdding: .day, value: offset, to: date),
                let run = calendar.date(
                    bySettingHour: clock.hour, minute: clock.minute, second: 0, of: day),
                run > date
            else { continue }
            let weekday = Self.weekdays[calendar.component(.weekday, from: run) - 1]
            if days.isEmpty || days.contains(weekday) { return run }
        }
        return nil
    }

    /// The hub's names for the weekdays, in the order of `Calendar`'s
    /// weekday numbers.
    private static let weekdays = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]

    private static func days(_ days: [String]) -> String {
        let set = Set(days)
        if set.isEmpty || set.count == 7 { return "Every day" }
        if set == ["mon", "tue", "wed", "thu", "fri"] { return "Weekdays" }
        if set == ["sat", "sun"] { return "Weekends" }
        let symbols = Calendar.current.weekdaySymbols
        let named = weekdays.indices.filter { set.contains(weekdays[$0]) }
            // Monday first.
            .sorted { ($0 + 6) % 7 < ($1 + 6) % 7 }
            .map { symbols[$0] }
        if named.count == 1 { return "\(named[0])s" }
        return named.map { String($0.prefix(3)) }.joined(separator: ", ")
    }

    private static func interval(_ every: String) -> String {
        guard let number = Int(every.dropLast()), let unit = every.last else {
            return "Every \(every)"
        }
        let word =
            switch unit {
            case "s": "second"
            case "m": "minute"
            case "h": "hour"
            case "d": "day"
            default: ""
            }
        if word.isEmpty { return "Every \(every)" }
        return number == 1 ? "Every \(word)" : "Every \(number) \(word)s"
    }

    private static func seconds(_ every: String) -> TimeInterval? {
        guard let number = Double(every.dropLast()), let unit = every.last else { return nil }
        let scale: Double? =
            switch unit {
            case "s": 1
            case "m": 60
            case "h": 3600
            case "d": 86400
            default: nil
            }
        return scale.map { number * $0 }
    }

    private static func clock(_ at: String) -> (hour: Int, minute: Int)? {
        let parts = at.split(separator: ":").compactMap { Int($0) }
        return parts.count == 2 ? (parts[0], parts[1]) : nil
    }

    private static func day(_ text: String) -> Date? {
        let parts = text.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return Calendar.current.date(
            from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }
}

extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
    var lowercasedFirst: String { prefix(1).lowercased() + dropFirst() }
}
