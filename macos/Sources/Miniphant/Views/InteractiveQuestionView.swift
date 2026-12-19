import HubSession
import MphantFFI
import SwiftUI

struct InteractiveQuestionView<FooterAction: View>: View {
    let machine: HubSession
    let session: Session
    let title: String
    let detail: String
    var pollInterval: Duration = .seconds(1)
    @ViewBuilder let footerAction: FooterAction

    @Environment(\.theme) private var theme
    @Environment(\.appLanguage) private var lang
    @ViewState private var question: Question?
    @ViewState private var excerpt = ""
    @ViewState private var selectedIndex = 0
    @ViewState private var hovered: Int?
    @ViewState private var draft = ""
    @ViewState private var ready = false
    @ViewState private var busy = false
    @ViewState private var revision = 0
    @ViewState private var changed = false
    @ViewState private var readError: String?
    @ViewState private var sendError: String?
    @FocusState private var focused: Bool

    private var enabled: Bool {
        machine.control && machine.state == .connected && ready && !busy
    }

    var body: some View {
        Card {
            CardTitle(title: title, detail: detail)
                .onTapGesture { if enabled { focused = true } }
            VStack(alignment: .leading, spacing: Space.x4) {
                let context = question?.text ?? excerpt
                if !context.isEmpty {
                    Text(context).textSelection(.enabled).padding(Space.x8)
                }
                selector
                HStack {
                    Text("❯").bold().foregroundStyle(theme.accent)
                    TextField(
                        lang.t("Type a response… (Enter to send)", "応答を入力…（Enterで送信）"), text: $draft
                    )
                    .textFieldStyle(.plain)
                    .onSubmit { send() }
                    IconButton(symbol: "arrow.up", label: lang.t("Send", "送信")) { send() }
                        .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .padding(Space.x8)
                .disabled(!enabled)
            }
            .font(.system(.body, design: .monospaced))
            .padding(Space.x6)
            .background(theme.codeBackground, in: RoundedRectangle(cornerRadius: Radius.tab))
            HStack {
                footerAction
                Spacer(minLength: 0)
                if !machine.control {
                    DetailText(lang.localized("This device is paired read-only"))
                } else {
                    Group {
                        if question?.choices.isEmpty ?? true {
                            Button("↵ Enter") { send("enter") }
                        }
                        Button(lang.t("esc Cancel", "Esc キャンセル")) { send("esc") }
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(theme.secondary)
                    .disabled(!enabled)
                }
            }
            if let error = readError ?? sendError { ErrorLine(message: error) }
            if changed {
                DetailText(lang.t("The prompt changed; nothing was sent", "質問が変わったため送信されませんでした"))
            }
        }
        .task(id: machine.state == .connected) { await poll() }
    }

    private var selector: some View {
        let choices = question?.choices ?? []
        return VStack(spacing: Space.x2) {
            ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                let selected = index == selectedIndex
                let label = choice.label
                Button {
                    send(choice.key)
                } label: {
                    HStack(alignment: .firstTextBaseline) {
                        Text(selected ? "❯" : " ").bold().foregroundStyle(theme.accent)
                        Text(label.hasPrefix(choice.key) ? label : "\(choice.key). \(label)")
                    }
                    .padding(Space.x6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        selected
                            ? (hovered == index && !focused ? theme.fill : theme.accentSoft)
                            : Color.clear,
                        in: RoundedRectangle(cornerRadius: Radius.tab)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusable(false)
                .onHover { inside in
                    if inside && enabled {
                        hovered = index
                        selectedIndex = index
                    } else if hovered == index {
                        hovered = nil
                    }
                }
            }
        }
        .frame(maxWidth: .infinity)
        .focusable()
        .focused($focused)
        .onKeyPress(.upArrow) { move(-1, count: choices.count) }
        .onKeyPress(.downArrow) { move(1, count: choices.count) }
        .onKeyPress(.return, phases: .down) { _ in
            send(choices.indices.contains(selectedIndex) ? choices[selectedIndex].key : "enter")
            return .handled
        }
        .onKeyPress(.escape, phases: .down) { _ in
            send("esc")
            return .handled
        }
        .onKeyPress(characters: CharacterSet(charactersIn: "123456789"), phases: .down) { press in
            guard press.modifiers.isEmpty, choices.contains(where: { $0.key == press.characters })
            else {
                return .ignored
            }
            send(press.characters)
            return .handled
        }
        .disabled(!enabled)
    }

    private func move(_ delta: Int, count: Int) -> KeyPress.Result {
        guard count > 0 else { return .ignored }
        selectedIndex = (selectedIndex + delta + count) % count
        return .handled
    }

    private func poll() async {
        ready = false
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            if !busy {
                let version = revision
                do {
                    let next = try await machine.question(session: session.id)
                    let screen =
                        next == nil ? try await machine.read(session: session.id, lines: 14) : ""
                    guard !Task.isCancelled else { return }
                    if revision == version {
                        if question != next { selectedIndex = 0 }
                        question = next
                        excerpt = screen.trimmingCharacters(in: .whitespacesAndNewlines)
                        readError = nil
                        ready = true
                    }
                } catch {
                    if !Task.isCancelled && revision == version {
                        readError = error.userMessage
                        ready = false
                    }
                }
            }
            try? await Task.sleep(for: pollInterval)
        }
    }

    private func send(_ key: String? = nil) {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard enabled, key != nil || !text.isEmpty else { return }
        revision += 1
        busy = true
        changed = false
        sendError = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                if let key, let question {
                    if case .changed(let now) = try await machine.answer(
                        session: session.id, seen: question.seen, keys: [key])
                    {
                        self.question = now
                        selectedIndex = 0
                        changed = true
                        ready = now != nil
                    }
                } else if let key {
                    try await machine.press([key], session: session.id)
                } else {
                    try await machine.prompt(text, session: session.id)
                    draft = ""
                }
            } catch {
                sendError = error.userMessage
            }
        }
    }
}

extension InteractiveQuestionView where FooterAction == EmptyView {
    init(
        machine: HubSession, session: Session, title: String, detail: String,
        pollInterval: Duration = .seconds(1)
    ) {
        self.init(
            machine: machine, session: session, title: title, detail: detail,
            pollInterval: pollInterval
        ) { EmptyView() }
    }
}
