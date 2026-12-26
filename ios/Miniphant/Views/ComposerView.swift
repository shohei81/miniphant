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
    @ViewState private var focused = false

    private var enabled: Bool { machine.control && machine.state == .connected }

    private var writesCommand: Bool { enabled && AgentView.isCommand(draft.text) }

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
            if !draft.attachments.isEmpty { attachments }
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
            .padding(.top, Space.x14)
            .padding(.bottom, Space.x4)
            HStack(spacing: 0) {
                more
                chip
                Spacer(minLength: Space.x4)
                sendButton
            }
            .padding(.horizontal, Space.x6)
            .padding(.bottom, Space.x6)
        }
        // A tap beside the text is meant for it.
        .contentShape(Rectangle())
        .onTapGesture { focused = true }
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

    // MARK: - What goes along

    private var more: some View {
        Menu {
            if Capture.takesPhotos {
                Button("Camera", symbol: .camera) {
                    Task {
                        if await Capture.cameraAllowed() {
                            showsCamera = true
                        } else {
                            failure = String(
                                localized: "Camera access is off. Allow it in Settings › Miniphant.")
                        }
                    }
                }
            }
            Button("Photos", symbol: .image) { showsPhotos = true }
            Button("Files", symbol: .paperclip) { showsFiles = true }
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

    private var attachments: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.x8) {
                ForEach(draft.attachments) { attachment in
                    AttachmentChip(
                        attachment: attachment,
                        retry: { draft.send(attachment, to: machine) },
                        remove: { draft.remove(attachment) })
                }
            }
            .padding(.horizontal, Space.x14)
            .padding(.top, Space.x12)
        }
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
                guard let data = picture.jpegData(compressionQuality: 0.95) else { throw .unreadable }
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
            do throws(PickedFile.Failure) { return .success(try read()) } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let file):
            failure = nil
            draft.attach(file, to: machine)
        case .failure(.unreadable):
            failure = String(localized: "\(name) could not be read.")
        case .failure(.tooLarge):
            failure = String(localized: "\(name) is larger than 32 MB.")
        }
    }

    // MARK: - Sending

    private var canSend: Bool { draft.isReady && enabled }

    @ViewBuilder
    private var sendButton: some View {
        if session.status == .working, draft.text.isEmpty, draft.attachments.isEmpty {
            SendButton(on: true, stops: true, action: stop)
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
                                Text(verbatim: prompt.name).type(.content).foregroundStyle(Theme.ink)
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

/// A file on its way to the machine or there: a tap sends it again after a
/// failure, the cross leaves it out.
private struct AttachmentChip: View {
    let attachment: Attachment
    let retry: () -> Void
    let remove: () -> Void

    var body: some View {
        HStack(spacing: Space.x8) {
            Button(action: retry) {
                HStack(spacing: Space.x8) {
                    if attachment.state == .sending {
                        Spinner()
                    } else if let picture = attachment.picture {
                        Image(uiImage: picture).resizable().scaledToFill()
                            .frame(width: 32, height: 32)
                            .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                    } else {
                        Icon(.file(attachment.name), size: 16)
                    }
                    Text(verbatim: attachment.name)
                        .lineLimit(1).truncationMode(.middle).frame(maxWidth: 140)
                    if attachment.state == .failed { Icon(.refresh, size: 16) }
                }
                .type(.control)
                .foregroundStyle(attachment.state == .failed ? Theme.danger : Theme.ink)
            }
            .buttonStyle(.plain)
            .disabled(attachment.state != .failed)
            .accessibilityLabel(label)
            Button(action: remove) {
                Icon(.x, size: 14)
                    .foregroundStyle(Theme.secondary)
                    .frame(width: 28, height: Size.button)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Remove \(attachment.name)")
        }
        .padding(.leading, Space.x10)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
    }

    private var label: Text {
        switch attachment.state {
        case .sending: Text("Sending \(attachment.name)")
        case .sent: Text(verbatim: attachment.name)
        case .failed: Text("\(attachment.name) did not reach the machine. Tap it to try again.")
        }
    }
}
