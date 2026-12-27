import Foundation
import HubSession

/// Runs a program to its end and hands back what it wrote: `launchctl`, the
/// hub the app carries, the user's shell.
enum Tool {
    struct Output: Sendable {
        let status: Int32
        let stdout: String
        let stderr: String

        var succeeded: Bool { status == 0 }

        /// What the program last said about why it failed, without the
        /// `Error:` a Rust program leads with.
        var complaint: String {
            let line =
                stderr.split(whereSeparator: \.isNewline).last.map(String.init)
                ?? "exit status \(status)"
            return line.hasPrefix("Error: ") ? String(line.dropFirst(7)) : line
        }
    }

    /// The program runs with the app's environment and `environment` over
    /// it, and with nothing to read. One that is still running after `timeout`
    /// seconds is ended. What it leaves running itself is not waited for.
    static func run(
        _ executable: URL, _ arguments: [String], environment: [String: String] = [:],
        timeout: TimeInterval? = nil
    ) async throws -> Output {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(
                    with: Result {
                        try runBlocking(executable, arguments, environment, timeout)
                    })
            }
        }
    }

    private static func runBlocking(
        _ executable: URL, _ arguments: [String], _ environment: [String: String],
        _ timeout: TimeInterval?
    ) throws -> Output {
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.environment = ProcessInfo.processInfo.environment.merging(environment) { $1 }
        process.standardInput = FileHandle.nullDevice
        let (out, err) = (Drain(), Drain())
        process.standardOutput = out.pipe
        process.standardError = err.pipe
        let ended = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in ended.signal() }
        try process.run()

        let deadline = timeout.map { DispatchTime.now() + $0 } ?? .distantFuture
        if ended.wait(timeout: deadline) == .timedOut {
            kill(process.processIdentifier, SIGKILL)
            ended.wait()
        }
        return Output(
            status: process.terminationStatus, stdout: out.written(), stderr: err.written())
    }

    /// Takes what a program writes out of its pipe as it comes: one that fills
    /// the pipe would never end.
    private final class Drain: Sendable {
        let pipe = Pipe()
        private let taken = Guarded(Data())
        /// As much as a pipe holds.
        private static let most = 64 * 1024

        init() {
            let end = pipe.fileHandleForReading
            _ = fcntl(end.fileDescriptor, F_SETFL, O_NONBLOCK)
            end.readabilityHandler = { [taken] end in
                if Self.take(from: end, into: taken) == 0 { end.readabilityHandler = nil }
            }
        }

        /// All that was written until now. The end of the pipe may be long in
        /// coming: whatever the program started has it open too.
        func written() -> String {
            let end = pipe.fileHandleForReading
            end.readabilityHandler = nil
            Self.take(from: end, into: taken)
            return String(decoding: taken.withLock { $0 }, as: UTF8.self)
        }

        /// How much there was: 0 at the end of the pipe, less while it is
        /// empty.
        @discardableResult
        private static func take(from end: FileHandle, into taken: Guarded<Data>) -> Int {
            taken.withLock { taken in
                var piece = [UInt8](repeating: 0, count: most)
                let count = read(end.fileDescriptor, &piece, most)
                if count > 0 { taken.append(contentsOf: piece[..<count]) }
                return count
            }
        }
    }
}
