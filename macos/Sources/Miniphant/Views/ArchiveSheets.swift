import AppKit
import HubSession
import ImportRules
import MphantFFI
import SwiftUI

/// Writes a bot's archive to the file the user chose, saying how far it got.
struct ExportSheet: View {
    let model: AppModel
    let request: AppModel.ExportRequest

    @Environment(\.dismiss) private var dismiss
    @ViewState private var done: UInt64 = 0
    @ViewState private var total: UInt64 = 0
    /// The archive's size once all of it is written.
    @ViewState private var size: UInt64?
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(title: "Export “\(title)”", message: Paths.shown(request.file)) {
            if let size {
                Text("The archive is written, \(Bytes.shown(size)).")
                    .text(.body)
            } else if failure == nil {
                LoadingLine(text: progress)
            }
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if size != nil {
                Button("Show in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([request.file])
                }
                .buttonStyle(.pill)
                Button("Done") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            } else if failure != nil {
                Button("Close") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
        // Not to be closed half way: the file is only in place once whole.
        .interactiveDismissDisabled(size == nil && failure == nil)
        .task { await run() }
    }

    private var title: String {
        model.machine(id: request.bot.machine)?.bot(named: request.bot.bot)?.title
            ?? request.bot.bot
    }

    private var progress: String {
        total == 0
            ? "The hub is packing the bot"
            : "Exporting, \(Bytes.shown(done)) of \(Bytes.shown(total))"
    }

    private func run() async {
        guard let machine = model.machine(id: request.bot.machine) else {
            failure = "The bot's machine is no longer paired."
            return
        }
        do {
            size = try await machine.export(request.bot.bot, to: request.file) { done, total in
                self.done = done
                self.total = total
            }
        } catch {
            failure = error.userMessage
        }
    }
}

/// Makes a bot from an archive: where it goes and under which name, then
/// the trust question when the archive asks for what only the user can
/// vouch for, the choice when its name is taken, and what the new bot is.
struct ImportSheet: View {
    let model: AppModel
    let request: AppModel.ImportRequest

    private enum Phase {
        case choosing
        case sending
        /// The archive asks for these; nothing was imported.
        case trust([String])
        /// A bot with this name exists on the machine.
        case taken(String)
        case imported(bot: String, notes: [String])
    }

    @Environment(\.dismiss) private var dismiss
    @ViewState private var phase = Phase.choosing
    @ViewState private var machineID: UUID?
    @ViewState private var name = ""
    /// The user agreed to what the archive asks for.
    @ViewState private var trusted = false
    /// The user is about to replace the bot of the taken name.
    @ViewState private var replacing = false
    @ViewState private var done: UInt64 = 0
    @ViewState private var total: UInt64 = 0
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(title: heading, message: message, width: Size.wideSheet) {
            content
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            actions
        }
        .interactiveDismissDisabled(isSending)
        .onAppear {
            let preferred = model.selectedMachine.flatMap { selected in
                model.machinesForNewBot.first { $0.id == selected.id }
            }
            machineID = (preferred ?? model.machinesForNewBot.first)?.id
        }
    }

    private var heading: String {
        switch phase {
        case .choosing, .sending: "Import a bot"
        case .trust: "Trust this bot?"
        case .taken(let name): "“\(name)” exists already"
        case .imported(let bot, _): "“\(title(of: bot))” is ready"
        }
    }

    private var message: String? {
        switch phase {
        case .choosing, .sending: Paths.shown(request.file)
        case .trust:
            "Nothing was imported yet. The archive asks for what follows; only import it if you know where it comes from."
        case .taken:
            replacing
                ? "The bot of that name is deleted with its instructions, memory, routines and conversation, and this one takes its place."
                : "Give the imported bot another name, or have it replace the one on the machine."
        case .imported: nil
        }
    }

    @ViewBuilder
    private var content: some View {
        switch phase {
        case .choosing:
            if model.machinesForNewBot.isEmpty {
                DetailText("No machine this Mac may add bots to is connected")
            }
            if model.machinesForNewBot.count > 1 {
                Field(label: "Machine") {
                    Select(
                        label: "Machine", selection: $machineID,
                        options: model.machinesForNewBot.map {
                            SelectOption(value: UUID?.some($0.id), title: $0.name)
                        },
                        wide: true)
                }
            }
            Field(label: "Name", note: "Optional; the name in the archive otherwise") {
                TextBox(label: "Name", prompt: "a-z, 0-9 and -", text: $name)
            }
        case .sending:
            LoadingLine(
                text: total == 0
                    ? "Opening the archive"
                    : "Sending, \(Bytes.shown(done)) of \(Bytes.shown(total))")
        case .trust(let reasons):
            Sentences(lines: reasons)
        case .taken:
            if !replacing {
                Field(label: "Another name") {
                    TextBox(label: "Another name", prompt: "a-z, 0-9 and -", text: $name)
                }
            }
        case .imported(_, let notes):
            Sentences(lines: notes)
        }
    }

    @ViewBuilder
    private var actions: some View {
        switch phase {
        case .choosing:
            cancel
            Button("Import") { send() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(machine == nil)
        case .sending:
            Spinner()
        case .trust:
            cancel
            Button("Import anyway") {
                trusted = true
                send()
            }
            .buttonStyle(.pill(.primary))
        case .taken(let taken):
            cancel
            if replacing {
                Button("Replace “\(taken)”") { send(replacing: taken) }
                    .buttonStyle(.pill(.danger))
            } else {
                Button("Replace…") { replacing = true }
                    .buttonStyle(.pill)
                Button("Import") { send() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(typedName == nil || typedName == taken)
            }
        case .imported(let bot, _):
            Button("Done") { dismiss() }
                .buttonStyle(.pill)
            Button("Open bot") {
                if let machine {
                    model.bot = BotRef(machine: machine.id, bot: bot)
                    model.show(.bots)
                }
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
        }
    }

    private var cancel: some View {
        Button("Cancel") { dismiss() }
            .buttonStyle(.pill)
            .keyboardShortcut(.cancelAction)
    }

    private var isSending: Bool {
        if case .sending = phase { true } else { false }
    }

    private var machine: HubSession? {
        model.machinesForNewBot.first { $0.id == machineID }
    }

    private var typedName: String? {
        let name = name.trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? nil : name
    }

    private func title(of bot: String) -> String {
        machine?.bot(named: bot)?.title ?? bot
    }

    /// Sends the archive with what was chosen so far, replacing the bot
    /// `confirmed` if the user confirmed that; the hub answers with the bot,
    /// or with what it needs to know first.
    private func send(replacing confirmed: String? = nil) {
        guard let machine else { return }
        let name = importName(typed: typedName, replacing: confirmed)
        let replace = confirmed != nil
        let previous = phase
        phase = .sending
        done = 0
        total = 0
        failure = nil
        Task {
            do {
                let outcome = try await machine.importBot(
                    from: request.file, name: name, replace: replace, trust: trusted
                ) { done, total in
                    self.done = done
                    self.total = total
                }
                switch outcome {
                case .imported(let bot, let notes):
                    phase = .imported(bot: bot, notes: notes)
                case .needsTrust(let reasons):
                    phase = .trust(reasons)
                case .nameTaken(let name):
                    replacing = false
                    phase = .taken(name)
                }
            } catch {
                // A hub before protocol 6 says a taken name in words only;
                // its sentence names the bot.
                if case ArchiveError.Refused(let message) = error,
                    let taken = message.firstMatch(of: #/^a bot named `([^`]+)` already exists/#)
                {
                    replacing = false
                    phase = .taken(String(taken.1))
                } else {
                    phase = isTaken(previous) ? previous : .choosing
                    failure = error.userMessage
                }
            }
        }
    }

    private func isTaken(_ phase: Phase) -> Bool {
        if case .taken = phase { true } else { false }
    }
}

/// What a bot remembers, its `MEMORY.md`: the bot writes it, the user may
/// read and correct it. A device paired read-only reads it.
struct MemorySheet: View {
    let model: AppModel
    let ref: BotRef

    @Environment(\.dismiss) private var dismiss
    @ViewState private var notes = NotesEditor()

    var body: some View {
        let machine = model.machine(id: ref.machine)
        let canEdit = machine?.control == true && machine?.state == .connected
        SheetFrame(
            title: "What “\(title)” remembers",
            message:
                "The bot writes this itself. Correct what is wrong; it reads the change when its next conversation starts.",
            width: Size.wideSheet
        ) {
            NotesField(
                label: "Memory", notes: notes, editable: canEdit,
                readOnly: machine?.control == false)
        } actions: {
            if notes.loading || notes.saving {
                Spinner()
            }
            if canEdit {
                Button("Cancel") { dismiss() }
                    .buttonStyle(.pill)
                    .keyboardShortcut(.cancelAction)
                Button(notes.conflict ? "Save anyway" : "Save") {
                    Task { if await notes.save(), !notes.conflict { dismiss() } }
                }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(!notes.canSave)
            } else {
                Button("Close") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
        .task {
            guard let machine else { return }
            notes.bind(
                read: { try await machine.memory(of: ref.bot) },
                write: { try await machine.setMemory($0, of: ref.bot) })
            await notes.load()
        }
    }

    private var title: String {
        model.machine(id: ref.machine)?.bot(named: ref.bot)?.title ?? ref.bot
    }
}

/// What every bot on a machine is told about the user: its hub's `USER.md`.
/// Opened from a bot's page; a device paired read-only reads it.
struct AboutYouSheet: View {
    let machine: HubSession

    @Environment(\.dismiss) private var dismiss
    @ViewState private var notes = NotesEditor()

    var body: some View {
        let connected = machine.state == .connected
        let canEdit = connected && machine.control
        SheetFrame(
            title: "About you",
            message:
                "What every bot on “\(machine.name)” knows about you: your name, how you like to be answered, what you work on. Bots read it with every conversation; it stays on the machine.",
            width: Size.wideSheet
        ) {
            NotesField(
                label: "About you", notes: notes, editable: canEdit,
                readOnly: connected && !machine.control)
            if !connected {
                DetailText("“\(machine.name)” is not connected")
            }
        } actions: {
            if notes.loading || notes.saving {
                Spinner()
            }
            if canEdit {
                Button("Cancel") { dismiss() }
                    .buttonStyle(.pill)
                    .keyboardShortcut(.cancelAction)
                Button(notes.conflict ? "Save anyway" : "Save") {
                    Task { if await notes.save(), !notes.conflict { dismiss() } }
                }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(!notes.canSave)
            } else {
                Button("Close") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
        // Again when the connection comes back.
        .task(id: connected) {
            guard connected else { return }
            notes.bind(
                read: { try await machine.userNotes() },
                write: { try await machine.setUserNotes($0) })
            await notes.load()
        }
    }
}

/// A notes file on a hub being edited: what was read, what is typed, and
/// whether the hub's copy changed meanwhile. Saving reads the hub's copy
/// again first, so what the bot added since is not lost unnoticed.
@MainActor
@Observable
final class NotesEditor {
    var text = ""
    /// What the hub had when it was last read.
    private(set) var original = ""
    private(set) var loading = true
    private(set) var saving = false
    /// The hub's copy changed since it was read; saving again replaces it.
    private(set) var conflict = false
    private(set) var failure: String?
    @ObservationIgnored private var read: (() async throws -> String)?
    @ObservationIgnored private var write: ((String) async throws -> Void)?

    static let limit = Int(maxNotesBytes())

    func bind(
        read: @escaping () async throws -> String, write: @escaping (String) async throws -> Void
    ) {
        self.read = read
        self.write = write
    }

    var tooLong: Bool { text.utf8.count > Self.limit }

    var canSave: Bool {
        !loading && !saving && !tooLong && (text != original || conflict)
    }

    func load() async {
        guard let read else { return }
        loading = true
        do {
            original = try await read()
            text = original
            conflict = false
            failure = nil
        } catch {
            failure = error.userMessage
        }
        loading = false
    }

    /// Takes the hub's copy, dropping what was typed.
    func reload() async {
        await load()
    }

    /// Returns whether the text was stored.
    func save() async -> Bool {
        guard let read, let write else { return false }
        saving = true
        defer { saving = false }
        do {
            if !conflict {
                let current = try await read()
                if current != original {
                    original = current
                    conflict = true
                    failure = nil
                    return false
                }
            }
            try await write(text)
            original = text
            conflict = false
            failure = nil
            return true
        } catch {
            failure = error.userMessage
            return false
        }
    }
}

/// A notes file in a text area, with what is the matter with it below.
struct NotesField: View {
    let label: String
    let notes: NotesEditor
    let editable: Bool
    /// Says why it cannot be changed.
    var readOnly = false
    var height: CGFloat = Size.notes

    var body: some View {
        @Bindable var notes = notes
        VStack(alignment: .leading, spacing: Space.x8) {
            TextArea(label: label, text: $notes.text, height: height, editable: editable)
                .disabled(notes.loading)
            if readOnly {
                DetailText("This device is paired read-only")
            }
            if notes.tooLong {
                ErrorLine(
                    message:
                        "That is more than \(Bytes.shown(UInt64(NotesEditor.limit))); the hub takes no more."
                )
            }
            if notes.conflict {
                HStack(spacing: Space.x8) {
                    ErrorLine(message: "It changed on the hub while you edited it")
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button("Take the hub's") { Task { await notes.reload() } }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
            if let failure = notes.failure {
                ErrorLine(message: failure)
            }
        }
    }
}

/// Sentences the hub wrote for the user, one under the other.
private struct Sentences: View {
    let lines: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                Text(line)
                    .text(.body)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// Sizes of files as people read them.
enum Bytes {
    static func shown(_ count: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: count), countStyle: .file)
    }
}

/// Paths as the user would write them.
enum Paths {
    static func shown(_ url: URL) -> String {
        (url.path as NSString).abbreviatingWithTildeInPath
    }
}
