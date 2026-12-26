import Foundation
import NotificationRules
import Observation
import SwiftUI

/// What the user chose in Settings and what the app remembers for the next
/// time, on this phone only.
@MainActor
@Observable
final class Preferences {
    // MARK: You and the look

    var theme: ThemeChoice { didSet { keep(theme.rawValue, .theme) } }
    var look: Look {
        didSet {
            keep(look.light.rawValue, .lightGround)
            keep(look.dark.rawValue, .darkGround)
        }
    }
    /// Of messages, in points; everything else goes along.
    var textSize: CGFloat { didSet { keep(Double(textSize), .textSize) } }

    // MARK: Agents

    /// The harness a new session starts with, `""` for a shell; `nil` takes
    /// the one started last.
    var defaultAgent: String? { didSet { keep(defaultAgent, .defaultAgent) } }
    /// The folder it starts in; `nil` takes the one used last.
    var defaultFolder: String? { didSet { keep(defaultFolder, .defaultFolder) } }
    /// Whether agents started from here open with their text field in Vim mode.
    var startsInVim: Bool { didSet { keep(startsInVim, .vim) } }
    var quickPrompts: [QuickPrompt] { didSet { QuickPrompts.save(quickPrompts, to: defaults) } }

    // MARK: Conversation

    /// Finished steps stay a list instead of one line.
    var opensSteps: Bool { didSet { keep(opensSteps, .opensSteps) } }
    /// Shows the end of the agent's screen while it works.
    var showsLive: Bool { didSet { keep(showsLive, .showsLive) } }
    /// The keyboard's Return sends instead of beginning a line.
    var returnSends: Bool { didSet { keep(returnSends, .returnSends) } }

    // MARK: Terminal

    var terminalFontSize: CGFloat { didSet { keep(Double(terminalFontSize), .terminalFontSize) } }
    /// Whether terminals are shown at the size the desktop gave them.
    var terminalKeepsSize: Bool { didSet { keep(terminalKeepsSize, .terminalKeepsSize) } }
    var keyRow: [RowKey] { didSet { keep(keyRow.map(\.id), .keyRow) } }
    var keepsScreenOn: Bool { didSet { keep(keepsScreenOn, .keepsScreenOn) } }

    // MARK: Notifications

    var notified: Set<NotificationKind> {
        didSet {
            keep(
                NotificationKind.allCases.filter { !notified.contains($0) }.map(\.rawValue),
                .notificationsOff)
        }
    }
    /// The machines that may not notify.
    var mutedMachines: Set<UUID> {
        didSet { keep(mutedMachines.map(\.uuidString).sorted(), .mutedMachines) }
    }

    // MARK: Security

    var locksApp: Bool { didSet { keep(locksApp, .locksApp) } }
    var hidesContent: Bool { didSet { keep(hidesContent, .hidesContent) } }

    // MARK: What was last

    /// What the last session started with: a harness, or `""` for a shell.
    @ObservationIgnored var lastHarness: String? { didSet { keep(lastHarness, .lastHarness) } }
    @ObservationIgnored var lastMachine: UUID? {
        didSet { keep(lastMachine?.uuidString, .lastMachine) }
    }

    /// What the machines this phone signs in to over SSH call it. A login of
    /// the same name takes the place of the one before, so two phones of one
    /// kind must not have the same.
    let deviceName: String

    @ObservationIgnored private let defaults: UserDefaults

    private enum Key: String {
        case theme, lightGround, darkGround, textSize
        case defaultAgent, defaultFolder
        case vim = "startsInVim"
        case opensSteps, showsLive, returnSends
        case terminalFontSize, terminalKeepsSize, keyRow, keepsScreenOn
        case notificationsOff, mutedMachines
        case locksApp, hidesContent
        case lastHarness, lastMachine, deviceMark
    }

    init(_ defaults: UserDefaults = .standard) {
        self.defaults = defaults
        func text(_ key: Key) -> String? { defaults.string(forKey: key.rawValue) }
        func texts(_ key: Key) -> [String]? { defaults.stringArray(forKey: key.rawValue) }
        func flag(_ key: Key, _ usual: Bool) -> Bool {
            defaults.object(forKey: key.rawValue) as? Bool ?? usual
        }
        func size(_ key: Key, _ usual: CGFloat) -> CGFloat {
            (defaults.object(forKey: key.rawValue) as? Double).map { CGFloat($0) } ?? usual
        }
        theme = text(.theme).flatMap(ThemeChoice.init) ?? .system
        look = Look(
            light: text(.lightGround).flatMap(Ground.init) ?? .white,
            dark: text(.darkGround).flatMap(Ground.init) ?? .graphite)
        textSize = size(.textSize, TextScale.usual)
        defaultAgent = text(.defaultAgent)
        defaultFolder = text(.defaultFolder)
        startsInVim = flag(.vim, true)
        quickPrompts = QuickPrompts.load(from: defaults)
        opensSteps = flag(.opensSteps, false)
        showsLive = flag(.showsLive, true)
        returnSends = flag(.returnSends, false)
        terminalFontSize = size(.terminalFontSize, TerminalView.defaultSize)
        terminalKeepsSize = flag(.terminalKeepsSize, false)
        keyRow = texts(.keyRow).map(RowKey.named) ?? RowKey.usual
        keepsScreenOn = flag(.keepsScreenOn, false)
        let off = Set(texts(.notificationsOff) ?? [])
        notified = Set(NotificationKind.allCases.filter { !off.contains($0.rawValue) })
        mutedMachines = Set((texts(.mutedMachines) ?? []).compactMap(UUID.init))
        locksApp = flag(.locksApp, false)
        hidesContent = flag(.hidesContent, false)
        lastHarness = text(.lastHarness)
        lastMachine = text(.lastMachine).flatMap(UUID.init)
        deviceName = "\(UIDevice.current.name) \(Self.mark(in: defaults))"
    }

    /// Four characters that tell this phone from others of its name.
    private static func mark(in defaults: UserDefaults) -> String {
        if let mark = defaults.string(forKey: Key.deviceMark.rawValue) { return mark }
        let mark = String(UUID().uuidString.prefix(4).lowercased())
        defaults.set(mark, forKey: Key.deviceMark.rawValue)
        return mark
    }

    private func keep(_ value: Any?, _ key: Key) {
        defaults.set(value, forKey: key.rawValue)
    }
}
