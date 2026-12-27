import Foundation
import Testing

@testable import Miniphant

private func shell(_ script: String, timeout: TimeInterval? = nil) async throws -> Tool.Output {
    try await Tool.run(URL(fileURLWithPath: "/bin/sh"), ["-c", script], timeout: timeout)
}

/// What each script leaves behind goes on for half a minute, with the
/// script's output open, and is ended here by the number the script printed.
@Test(arguments: [
    ("sleep 30 & echo $!", TimeInterval?.none, true),
    ("sleep 30 & echo $!; wait", 0.5, false),
])
func whatAShellLeavesRunningIsNotWaitedFor(
    script: String, timeout: TimeInterval?, succeeds: Bool
) async throws {
    let start = ContinuousClock.now
    let output = try await shell(script, timeout: timeout)
    #expect(start.duration(to: .now) < .seconds(15))
    #expect(output.succeeded == succeeds)
    let left = try #require(pid_t(output.stdout.trimmingCharacters(in: .whitespacesAndNewlines)))
    kill(left, SIGKILL)
}

@Test func moreThanAPipeHoldsComesWhole() async throws {
    let output = try await shell(
        "head -c 300000 /dev/zero | tr '\\0' o; head -c 300000 /dev/zero | tr '\\0' e >&2; exit 3")
    #expect(output.status == 3)
    #expect(output.stdout == String(repeating: "o", count: 300_000))
    #expect(output.stderr == String(repeating: "e", count: 300_000))
}
