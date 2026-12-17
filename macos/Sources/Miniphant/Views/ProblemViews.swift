import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// Why a bot could not answer: the hub's sentence and, under it, what can be
/// done about it from here. Trying again, when that can help; the one fix
/// the hub names, when the app can apply it (signing in and installing
/// happen on the bot's machine, and the sentence says so); and the error
/// itself for whoever wants it. A hub that only sends words gets no buttons.
struct ProblemLine: View {
    let model: AppModel
    let machine: HubSession
    let bot: Bot
    let message: ChatMessage
    /// Runs when the bot was asked again; its answer comes at the end.
    let onRetry: () -> Void

    /// True from the click until the hub has taken the request.
    @ViewState private var asking = false
    /// Why the hub did not try again, in its words.
    @ViewState private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            ErrorLine(message: message.text, style: .chat)
            if let problem = message.problem {
                actions(for: problem)
            }
            if let failure {
                ErrorLine(message: failure)
                    // Not part of the conversation a search looks through.
                    .environment(\.searchMarks, nil)
            }
        }
    }

    private func actions(for problem: Problem) -> some View {
        // A problem that ended a voice call left no message to answer
        // again, and the engine it is about is the voice model.
        let fixed = machine.chat(for: bot.name).fixed.contains(message.seq)
        let canRetry = !problem.voice && (problem.retry || fixed)
        let secret = problem.fix == .addKey ? problem.secret : nil
        let changesEngine = problem.fix == .changeEngine
        return HStack(spacing: Space.x8) {
            Group {
                if canRetry {
                    Button("Try again", action: retry)
                        .disabled(bot.busy || asking)
                        .help("Have the bot answer the same message again")
                }
                if let secret {
                    Button("Add key") {
                        model.addingKey = AppModel.KeyRequest(
                            machine: machine, sentence: message.text, secret: secret)
                    }
                    .help("Store the key in the hub's vault")
                }
                if changesEngine {
                    Button("Change engine") {
                        if problem.voice {
                            model.showVoiceSettings(for: machine)
                        } else {
                            model.botSheet = .edit(ref)
                        }
                    }
                    .help(problem.voice ? "Open the voice settings" : "Open the bot's settings")
                }
            }
            .buttonStyle(.pill(height: Size.smallButton))
            .disabled(!machine.control || machine.state != .connected)
            Button("Details") {
                model.problemDetail = AppModel.ProblemRef(bot: ref, seq: message.seq)
            }
            .buttonStyle(.pill(.plain, height: Size.smallButton))
            .help("Show the error as the hub recorded it")
            // Alone, its word starts where the sentence above starts.
            .padding(.leading, canRetry || secret != nil || changesEngine ? 0 : -Space.x4)
        }
    }

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    private func retry() {
        asking = true
        Task {
            do {
                try await machine.retry(message.seq, bot: bot.name)
                failure = nil
                onRetry()
            } catch {
                failure = error.userMessage
            }
            asking = false
        }
    }
}

/// Takes the key a problem asks for and stores it in the hub's vault. The
/// key is typed into a secure field, goes to the hub and nowhere else, and
/// is not kept.
struct AddKeySheet: View {
    let request: AppModel.KeyRequest

    @Environment(\.dismiss) private var dismiss
    @ViewState private var key = ""
    @ViewState private var busy = false
    @ViewState private var failure: String?
    @FocusState private var focused: Bool

    var body: some View {
        SheetFrame(title: "Add key", message: request.sentence, width: Size.dialog) {
            Field(
                label: "API key",
                note:
                    "Goes to the vault of the hub on “\(request.machine.name)” as “\(request.secret)”, not kept on this Mac"
            ) {
                TextBox(label: "API key", text: $key, secure: true)
                    .focused($focused)
            }
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if busy {
                Spinner()
            }
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Add", action: store)
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(busy || typed.isEmpty)
        }
        .onAppear { focused = true }
    }

    private var typed: String {
        key.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func store() {
        let secret = typed
        busy = true
        Task {
            do {
                try await request.machine.setSecret(secret, named: request.secret)
                key = ""
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}

/// The error behind a problem message, as the hub kept it: fetched when
/// asked for, shown as the machine text it is, and copied in one click.
struct ProblemDetailSheet: View {
    let model: AppModel
    let ref: AppModel.ProblemRef

    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @ViewState private var detail: String?
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(
            title: "Details",
            message: "The error as the hub recorded it, with keys and tokens removed.",
            width: Size.wideSheet
        ) {
            if let detail, detail.isEmpty {
                Text("The machine kept no details for this.")
                    .text(.body)
                    .foregroundStyle(theme.secondary)
            } else if let detail {
                Well(text: detail, wraps: true)
            } else if let failure {
                ErrorLine(message: failure)
            } else {
                LoadingLine(text: "Fetching")
            }
        } actions: {
            Button("Copy") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(detail ?? "", forType: .string)
            }
            .buttonStyle(.pill)
            .disabled(detail?.isEmpty ?? true)
            // Esc closes it: nothing in the sheet takes the keyboard.
            Button("Close") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
        }
        .task { await load() }
    }

    private func load() async {
        guard let machine = model.machine(id: ref.bot.machine) else {
            failure = "This machine is no longer paired."
            return
        }
        do {
            detail = try await machine.problemDetail(ref.seq, bot: ref.bot.bot)
        } catch {
            failure = error.userMessage
        }
    }
}
