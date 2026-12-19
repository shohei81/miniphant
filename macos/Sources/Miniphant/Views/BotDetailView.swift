import Foundation
import HubSession
import MphantFFI
import SwiftUI

/// One bot: its name, the ways to call it and to open its page, and below
/// that its conversation, or its page. Nothing here names its engine; the
/// page does, under More.
struct BotDetailView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    let ref: BotRef

    var body: some View {
        if let bot = machine.bot(named: ref.bot) {
            let onCall = model.call.map { $0.ref == ref && $0.isUp } ?? false
            let onPage = model.botPage == ref
            let onBrowser = model.botBrowser == ref
            VStack(spacing: 0) {
                PaneHeader(name: bot.title, detail: "\(bot.engineLabel) · \(machine.name)") {
                    IconButton(
                        symbol: "waveform",
                        label: onCall ? lang.localized("End call") : lang.localized("Call"),
                        on: onCall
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
                        IconButton(
                            symbol: "macwindow", label: lang.localized("Browser"), on: onBrowser
                        ) {
                            model.botBrowser = onBrowser ? nil : ref
                        }
                    }
                    IconButton(symbol: "info.circle", label: lang.localized("Bot page"), on: onPage)
                    {
                        model.botPage = onPage ? nil : ref
                    }
                    IconMenu(symbol: "ellipsis", label: lang.localized("More")) {
                        [
                            .item(lang.localized("Memory…")) { model.memory = ref },
                            .item(lang.localized("Routines…")) { model.routines = ref },
                            .item(lang.localized("Export…")) { model.exportBot(ref) },
                            .separator,
                            .item(lang.localized("Edit bot…"), enabled: machine.control) {
                                model.botSheet = .edit(ref)
                            },
                            .item(lang.localized("New conversation…"), enabled: machine.control) {
                                model.resettingBot = ref
                            },
                            .separator,
                            .item(lang.localized("Remove bot…"), enabled: machine.control) {
                                model.removingBot = ref
                            },
                        ]
                    }
                }
                if let warning = model.botWarning(of: ref) {
                    HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                        DetailText(warning)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        IconButton(symbol: "xmark", label: lang.t("Dismiss", "閉じる")) {
                            model.clearBotWarning(of: ref)
                        }
                    }
                    .padding(.horizontal, Space.x24)
                    .padding(.vertical, Space.x8)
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
            EmptyNote(lang.t("This bot was removed", "このボットは削除されました"))
        } else {
            ConnectingView(machine: machine)
        }
    }
}

/// The way from a bot's page or its browser back to its conversation: a
/// Back button at the top, Cmd-W, and Esc unless the page under it needs
/// that key.
struct BackToChat: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let bot: Bot
    /// False while Esc belongs to what is on show, e.g. a browser the user
    /// took over.
    var escape = true

    var body: some View {
        HStack(spacing: Space.x8) {
            Button(action: back) {
                Label(lang.t("Back", "戻る"), systemImage: "chevron.backward")
            }
            .buttonStyle(.pill)
            .keyboardShortcut(escape ? KeyboardShortcut.cancelAction : nil)
            .help(lang.t("Back to the conversation with \(bot.title)", "\(bot.title) との会話に戻る"))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.x20)
        .padding(.bottom, Space.x8)
        // Cmd-W leads back rather than closing the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button(lang.t("Back to the conversation", "会話に戻る"), action: back)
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
    /// Shown on the bot's page and in its header.
    var engineLabel: String {
        model.map { "\(engine) · \($0)" } ?? engine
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
}
