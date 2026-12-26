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
    /// it, and with `input` to read. One that is still running after
    /// `timeout` seconds is ended.
    static func run(
        _ executable: URL, _ arguments: [String], environment: [String: String] = [:],
        input: String? = nil, timeout: TimeInterval? = nil
    ) async throws -> Output {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(
                    with: Result {
                        try runBlocking(executable, arguments, environment, input, timeout)
                    })
            }
        }
    }

    private static func runBlocking(
        _ executable: URL, _ arguments: [String], _ environment: [String: String],
        _ input: String?, _ timeout: TimeInterval?
    ) throws -> Output {
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.environment = ProcessInfo.processInfo.environment.merging(environment) { $1 }
        if let input {
            // A line fits into the pipe before anybody reads it.
            let given = Pipe()
            try given.fileHandleForWriting.write(contentsOf: Data(input.utf8))
            try given.fileHandleForWriting.close()
            process.standardInput = given
        } else {
            process.standardInput = FileHandle.nullDevice
        }
        let (out, err) = (Pipe(), Pipe())
        process.standardOutput = out
        process.standardError = err
        try process.run()

        let pid = process.processIdentifier
        let deadline = timeout.map { seconds in
            let item = DispatchWorkItem { kill(pid, SIGKILL) }
            DispatchQueue.global().asyncAfter(deadline: .now() + seconds, execute: item)
            return item
        }
        // Both pipes are drained at once: a program that fills one while
        // this side waits on the other would never end.
        let errors = Guarded(Data())
        let drained = DispatchGroup()
        let errorHandle = err.fileHandleForReading
        DispatchQueue.global().async(group: drained) {
            let data = errorHandle.readDataToEndOfFile()
            errors.withLock { $0 = data }
        }
        let output = out.fileHandleForReading.readDataToEndOfFile()
        drained.wait()
        process.waitUntilExit()
        deadline?.cancel()
        return Output(
            status: process.terminationStatus,
            stdout: String(decoding: output, as: UTF8.self),
            stderr: String(decoding: errors.withLock { $0 }, as: UTF8.self))
    }
}
