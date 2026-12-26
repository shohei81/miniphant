import Foundation
import MphantFFI
import Testing

@testable import Miniphant

struct ThemeTests {
    /// The phone draws the terminal's ground itself where no row is; the core
    /// has to be given the same one.
    @Test(arguments: Ground.allCases)
    func aTerminalStandsOnTheAppsGround(ground: Ground) {
        #expect(ground.palette.background == ground.terminal.background)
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
