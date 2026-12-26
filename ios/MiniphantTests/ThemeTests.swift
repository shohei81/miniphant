import Foundation
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

struct ThemeTests {
    /// The phone draws the terminal's ground itself where no row is; the core
    /// has to be given the same one.
    @Test(
        arguments: Ground.light + Ground.dark
            + ColorFamily.all.flatMap { [$0.light, $0.dark].compactMap { $0 } })
    func aTerminalStandsOnTheAppsGround(ground: Ground) {
        #expect(ground.palette.background == ground.terminal.background)
    }

    @Test func aThemeWithOneMemberDecidesBetweenLightAndDark() throws {
        let tokyo = try #require(ColorFamily.named("Tokyo Night"))
        #expect(Look(family: tokyo).ground(.light).isDark == false)
        #expect(Look(family: tokyo).scheme(.light) == .light)
        let dark = try #require(ColorFamily.all.first { $0.light == nil })
        #expect(Look(family: dark).ground(.light) == dark.dark)
        #expect(Look(family: dark).scheme(.light) == .dark)
        #expect(Look().scheme(.system) == nil)
    }

    @Test @MainActor func theChosenColoursAreKept() throws {
        let name = "ThemeTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        // One that did not come to its end may have left something.
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        let preferences = Preferences(defaults)
        #expect(preferences.look == Look())
        preferences.look = Look(light: .paper, dark: .black, family: ColorFamily.all.last)
        #expect(Preferences(defaults).look == preferences.look)
        preferences.look.family = nil
        #expect(Preferences(defaults).look == Look(light: .paper, dark: .black))
    }

    /// An icon without its drawing shows as nothing at all, and nothing fails.
    @Test func everyIconIsAmongTheResources() {
        let icons = URL(filePath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Miniphant/Assets.xcassets/Icons")
        let agents = (knownAgents + [nil]).map { agentIcon(harness: $0) }
        let kinds: [StepKind] = [
            .run, .edit, .read, .search, .web, .agent, .plan, .ask, .compact, .tool,
        ]
        for name in Symbol.allCases.map(\.rawValue) + agents + kinds.map({ stepIcon(kind: $0) }) {
            let drawing = icons.appending(path: "\(name).imageset").path
            #expect(FileManager.default.fileExists(atPath: drawing), "\(name)")
        }
    }
}
