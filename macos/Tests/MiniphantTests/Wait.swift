/// Returns once it is so, or gives up after ten seconds, as a busy Mac may need.
@MainActor
func wait(until isSo: () -> Bool) async throws {
    for _ in 0..<1000 where !isSo() { try await Task.sleep(for: .milliseconds(10)) }
}
