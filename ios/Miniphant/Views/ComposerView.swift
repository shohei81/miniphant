import HubSession
import MphantFFI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Where a message is written: a card of two rows, the text and, under it,
/// what can go along, what the agent says of itself, and the button that
/// sends or, while a turn runs and nothing is written, stops.
struct ComposerView: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    @Bindable var draft: Draft
    /// What the agent says of itself: its model, its mode.
    var about: [String] = []
    /// There is something to stop while nothing is written.
    let stops: Bool
    let send: () -> Void
    /// Sends one of the agent's commands, in place of what is written of it.
    let run: (AgentCommand) -> Void
    let stop: () -> Void
    let openAgent: () -> Void
    /// The agent's commands, asked for when a `/` begins the text.
    @ViewState private var commands: [AgentCommand] = []
    @ViewState private var showsPhotos = false
    @ViewState private var showsCamera = false
    @ViewState private var showsFiles = false
    @ViewState private var showsPrompts = false
    @ViewState private var failure: String?
    /// The camera was asked for, and iOS keeps it from the app.
    @ViewState private var needsCamera = false
    @ViewState private var focused = false

    /// Without a connection a message waits for it.
    private var enabled: Bool { machine.control && !machine.isStopped }
    private var connected: Bool { machine.state == .connected }

    private var writesCommand: Bool { enabled && connected && AgentView.isCommand(draft.text) }

    var body: some View {
        let offers = writesCommand ? AgentView.offers(draft.text, among: commands) : []
        VStack(spacing: Space.x8) {
            if !offers.isEmpty {
                CommandOffers(written: draft.text, commands: offers, run: run) {
                    draft.text = $0.name + " "
                    focused = true
                }
            }
            card
        }
        .padding(.horizontal, Space.x16)
        .padding(.bottom, Space.x8)
        .task(id: writesCommand) {
            guard writesCommand,
                let list = try? await machine.agentCommands(session: session.id), !list.isEmpty
            else { return }
            commands = list
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let failure { ErrorLine(text: failure).padding([.horizontal, .top], Space.x14) }
            if needsCamera {
                HStack(spacing: Space.x8) {
                    Text("Allow the camera in Settings › Miniphant.").type(.control)
                        .foregroundStyle(Theme.ink)
                    Spacer(minLength: 0)
                    Button("Open settings") {
                        needsCamera = false
                        openSystemSettings()
                    }
                    .buttonStyle(.smallPill)
                }
                .padding([.horizontal, .top], Space.x14)
            }
            if let context = session.context, context.isNearlyFull { nearlyFull(context) }
            if !draft.attachments.isEmpty {
                AttachmentTiles(draft: draft, machine: machine)
                    .padding([.horizontal, .top], Space.x14)
            }
            MessageField(
                text: $draft.text, focused: $focused, returnSends: model.preferences.returnSends,
                send: { if canSend { send() } },
                pastePictures: { pictures in Task { await attach(pictures) } }
            )
            .overlay(alignment: .topLeading) {
                if draft.text.isEmpty {
                    Text("Message \(session.runs)").type(.content).foregroundStyle(Theme.tertiary)
                        .lineLimit(1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .accessibilityLabel("Message \(session.runs)")
            .padding(.horizontal, Space.x16)
            .padding(.top, draft.attachments.isEmpty ? Space.x14 : Space.x10)
            .padding(.bottom, Space.x4)
            HStack(spacing: 0) {
                more
                chip
                if let context = session.context { figure(context) }
                Spacer(minLength: Space.x4)
                sendButton
            }
            .padding(.horizontal, Space.x6)
            .padding(.bottom, Space.x6)
        }
        // A tap beside the text is meant for it.
        .contentShape(Rectangle())
        .onTapGesture { focused = true }
        .onChange(of: draft.text.isEmpty) { _, isEmpty in if isEmpty { failure = nil } }
        .disabled(!enabled)
        .panel()
        .picksPhotos(isPresented: $showsPhotos, picked: attach)
        .fileImporter(
            isPresented: $showsFiles, allowedContentTypes: [.item], allowsMultipleSelection: true
        ) { result in
            guard case .success(let urls) = result else { return }
            Task { await attach(urls) }
        }
        .fullScreenCover(isPresented: $showsCamera) {
            CameraPicker { photo in
                showsCamera = false
                if let photo { Task { await attach([photo]) } }
            }
            .ignoresSafeArea()
        }
        .sheet(isPresented: $showsPrompts) {
            PromptSheet(prompts: model.preferences.quickPrompts) { prompt in
                draft.text += draft.text.isEmpty ? prompt.text : "\n" + prompt.text
                focused = true
            }
        }
    }

    /// The agent and what it says of itself; a tap leads to its own dialogs.
    private var chip: some View {
        Button(action: openAgent) {
            HStack(spacing: Space.x6) {
                AgentMark(agent: session.agent, size: 14)
                Text(verbatim: about.isEmpty ? session.runs : about.joined(separator: " · "))
                    .type(.control).lineLimit(1).truncationMode(.tail)
            }
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x10)
            .frame(minHeight: Size.control)
            .background(Theme.fill, in: Capsule())
            .frame(minHeight: Size.iconButton)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint("Model, mode and commands")
    }

    // MARK: - How full the context is

    /// How full it is; a tap says it in tokens and offers to make it shorter.
    private func figure(_ context: ContextUse) -> some View {
        Menu {
            Section(context.detail) {
                if let command = context.compact {
                    Button {
                        shorten(with: command)
                    } label: {
                        Text(verbatim: command)
                    }
                }
            }
        } label: {
            Text(verbatim: context.figure).type(.control).monospacedDigit().fixedSize()
                .foregroundStyle(context.isNearlyFull ? Theme.attentionText : Theme.secondary)
                .padding(.horizontal, Space.x10)
                .frame(minHeight: Size.iconButton)
                .contentShape(Rectangle())
        }
        .plainMenu()
        .accessibilityLabel(
            context.percent.map { Text("Context \($0) % full") } ?? Text(verbatim: context.detail))
    }

    private func nearlyFull(_ context: ContextUse) -> some View {
        Button {
            if let command = context.compact { shorten(with: command) }
        } label: {
            HStack(spacing: Space.x6) {
                Icon(.gauge, size: 16).foregroundStyle(Theme.attention)
                Group {
                    if let command = context.compact {
                        Text("Context \(context.percent ?? 0) % full · \(command)")
                    } else {
                        Text("Context \(context.percent ?? 0) % full")
                    }
                }
                .type(.control).foregroundStyle(Theme.secondary)
            }
            .frame(maxWidth: .infinity, minHeight: Size.iconButton, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .allowsHitTesting(context.compact != nil)
        .padding(.horizontal, Space.x16)
        .padding(.bottom, -Space.x10)
    }

    /// Only written: the user sends it.
    private func shorten(with command: String) {
        if draft.begin(with: command) {
            focused = true
        } else {
            failure = String(localized: "Send or clear your message first.")
        }
    }

    // MARK: - What goes along

    private var more: some View {
        Menu {
            if Capture.takesPhotos {
                Button("Camera", symbol: .camera) {
                    Task {
                        needsCamera = await !Capture.cameraAllowed()
                        showsCamera = !needsCamera
                    }
                }
                .disabled(!connected)
            }
            Button("Photos", symbol: .image) { showsPhotos = true }.disabled(!connected)
            Button("Files", symbol: .paperclip) { showsFiles = true }.disabled(!connected)
            Section {
                if session.agent != nil {
                    Button("Commands", symbol: .squareSlash) {
                        if draft.text.isEmpty { draft.text = "/" }
                        focused = true
                    }
                }
                if !model.preferences.quickPrompts.isEmpty {
                    Button("Quick prompts", symbol: .zap) { showsPrompts = true }
                }
            }
        } label: {
            IconSpot(symbol: .plus, size: 20)
        }
        // In the order written, although the menu opens upwards.
        .menuOrder(.fixed)
        .plainMenu()
        .accessibilityLabel("Attach")
    }

    private var photoName: String {
        String(localized: "Photo") + " \(draft.attachments.count + 1)"
    }

    private func attach(_ pictures: [Data?]) async {
        for data in pictures {
            let name = photoName
            await attach(named: name) { () throws(PickedFile.Failure) in
                guard let data else { throw .unreadable }
                return try PickedFile.photo(data, name: name)
            }
        }
    }

    private func attach(_ pictures: [UIImage]) async {
        for picture in pictures {
            let name = photoName
            await attach(named: name) { () throws(PickedFile.Failure) in
                guard let data = picture.jpegData(compressionQuality: 0.95) else {
                    throw .unreadable
                }
                return try PickedFile.photo(data, name: name)
            }
        }
    }

    private func attach(_ urls: [URL]) async {
        for url in urls {
            await attach(named: url.lastPathComponent) { () throws(PickedFile.Failure) in
                try PickedFile.file(at: url)
            }
        }
    }

    /// Reads the file away from the main thread, which a large one would hold
    /// up, and sends it.
    private func attach(
        named name: String, _ read: @escaping @Sendable () throws(PickedFile.Failure) -> PickedFile
    ) async {
        let result = await Task.detached { () -> Result<PickedFile, PickedFile.Failure> in
            do throws(PickedFile.Failure) { return .success(try read()) } catch {
                return .failure(error)
            }
        }.value
        switch result {
        case .success(let file):
            failure = nil
            draft.attach(file, to: machine.id, upload: machine.upload)
        case .failure(.unreadable):
            failure = String(localized: "Choose \(name) again. It could not be read.")
        case .failure(.tooLarge):
            failure = String(localized: "Choose a file of up to 32 MB. \(name) is larger.")
        }
    }

    // MARK: - Sending

    private var canSend: Bool { draft.isReady && enabled }

    @ViewBuilder
    private var sendButton: some View {
        if stops, draft.text.isEmpty, draft.attachments.isEmpty {
            SendButton(on: connected, stops: true, action: stop).disabled(!connected)
        } else {
            SendButton(on: draft.isReady, action: send).disabled(!canSend)
        }
    }
}

/// Sends, on the accent when there is something to send; or stops the agent.
struct SendButton: View {
    let on: Bool
    var stops = false
    let action: () -> Void
    @ViewState private var pressed = 0

    var body: some View {
        Button {
            pressed += 1
            action()
        } label: {
            Group {
                if stops {
                    RoundedRectangle(cornerRadius: 3).frame(width: 12, height: 12)
                } else {
                    Icon(.arrowUp, size: 20)
                }
            }
            .foregroundStyle(on ? Theme.onAccent : Theme.tertiary)
            .frame(width: Size.send, height: Size.send)
            .background(on ? Theme.accent : Theme.fill, in: Circle())
            .frame(width: Size.iconButton, height: Size.iconButton)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(stops ? "Stop" : "Send")
        .sensoryFeedback(.impact(weight: .light), trigger: pressed)
    }
}

/// The prompts the user sends often, to put one into the message.
private struct PromptSheet: View {
    let prompts: [QuickPrompt]
    let pick: (QuickPrompt) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Space.x8) {
            SheetHeader(title: String(localized: "Quick prompts"), close: { dismiss() }) {
                Icon(.zap).foregroundStyle(Theme.secondary)
            }
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(prompts) { prompt in
                        Button {
                            pick(prompt)
                            dismiss()
                        } label: {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(verbatim: prompt.name).type(.content).foregroundStyle(
                                    Theme.ink)
                                Text(verbatim: prompt.text).type(.caption)
                                    .foregroundStyle(Theme.secondary).lineLimit(2)
                            }
                            .multilineTextAlignment(.leading)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.vertical, Space.x8)
                        }
                        .buttonStyle(RowStyle())
                    }
                }
                .padding(.horizontal, Space.x6)
            }
        }
        .sheetPage(detents: [.medium, .large])
    }
}
