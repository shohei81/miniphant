import MphantFFI
import SwiftUI
import UniformTypeIdentifiers

/// What the user does in the composer apart from pressing keys, which go to
/// the desk first.
struct ComposerActions {
    /// The native field changed: its text, and its cursor in Unicode scalars.
    let written: (_ text: String, _ cursor: Int) -> Void
    /// A click on a character, or a drag to one, while the field is not the
    /// native one's to edit.
    let compose: (_ at: Int, _ extend: Bool) -> Void
    /// A click beside the text: the composer gets the keyboard.
    let ground: () -> Void
    /// Lists what the agent, its model or its effort can be instead.
    let run: (DeskStripPart) -> Void
    /// Writes the command that shortens the agent's context.
    let compact: () -> Void
    let offer: (Int) -> Void
    /// Sends, or stops the agent.
    let send: () -> Void
    /// Lets the user choose files.
    /// Nil where words are all that can be sent.
    let attach: (() -> Void)?
    let detach: (Int) -> Void
    /// Shows one of the files beside the conversation.
    let open: (TileFile) -> Void
    /// Files and pictures were pasted or dropped.
    let drop: ([ComposerDrop]) -> Void
}

enum ComposerDrop: Equatable, Sendable {
    case file(URL)
    /// A picture that is no file yet.
    case data(Data, name: String)

    var name: String {
        switch self {
        case .file(let url): url.lastPathComponent
        case .data(_, let name): name
        }
    }

    /// Reads a file away from the main thread.
    func data() async throws -> Data {
        switch self {
        case .file(let url):
            try await Task.detached(priority: .userInitiated) { try Data(contentsOf: url) }.value
        case .data(let data, _): data
        }
    }
}

/// Where the user writes to an agent, at the end of a conversation: the
/// files that go along, the text, and what the agent says of itself.
struct DeskComposerView: View {
    let composer: DeskComposer
    /// The session it writes to; none while that is on its way.
    let session: DeskSessionRef?
    /// The mark of the agent.
    let icon: String?
    /// It has the keyboard.
    let focused: Bool
    /// How tall it may grow before its text scrolls.
    let limit: CGFloat
    let actions: ComposerActions
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var targeted = false

    private static let quietRow = Size.tab

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            if !composer.attachments.isEmpty {
                FileTiles(
                    files: composer.attachments.map(TileFile.init), onOpen: actions.open,
                    onRemove: actions.detach
                )
                .padding(.bottom, Space.x4)
            }
            ComposerField(
                composer: composer, session: session, focused: focused,
                limit: max(
                    TextStyle.chat.lineHeight * 2,
                    limit - Space.x14 * 2 - Space.x6 - Self.quietRow
                ), label: lang.t("Message", "メッセージ"), actions: actions)
            quiet
        }
        .padding(.horizontal, Space.x14)
        .padding(.top, Space.x14)
        .padding(.bottom, Space.x10)
        .contentShape(Rectangle())
        .onTapGesture(perform: actions.ground)
        .panel()
        .holdsKeyboard(focused || targeted, radius: Radius.panel)
        .onDrop(of: [.fileURL, .image], isTargeted: $targeted) { providers in
            Task {
                let drops = await Self.load(providers)
                if !drops.isEmpty { actions.drop(drops) }
            }
            return true
        }
        .overlay(alignment: .top) {
            if let offers = composer.offers, !offers.rows.isEmpty {
                OffersView(offers: offers, onPick: actions.offer)
                    // Its foot stands over the composer; it grows upwards.
                    .frame(height: 0, alignment: .bottom)
                    .offset(y: -Space.x6)
            }
        }
    }

    private var quiet: some View {
        HStack(spacing: Space.x6) {
            // The fullest of these that there is room for.
            ViewThatFits(in: .horizontal) {
                ForEach(QuietRow.steps(of: composer), id: \.self) { about(as: $0) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let attach = actions.attach {
                Button(action: attach) {
                    Icon(.paperclip, size: Size.largeIcon)
                        .foregroundStyle(theme.secondary)
                        .frame(width: Size.tab, height: Size.tab)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(lang.t("Attach files", "ファイルを添付"))
                .accessibilityLabel(lang.t("Attach files", "ファイルを添付"))
            }
            sendButton
        }
        .frame(height: Self.quietRow)
        .padding(.trailing, -Space.x4)
    }

    private func about(as row: QuietRow) -> some View {
        HStack(spacing: Space.x6) {
            if !composer.strip.isEmpty {
                HStack(spacing: Space.x2) {
                    ForEach(composer.strip.filter { row.shows($0.part) }, id: \.part) { item in
                        RunButton(
                            item: item, named: row.agent || item.part != .agent,
                            bare: row.cut
                        ) { actions.run(item.part) }
                    }
                }
                // Its first button's icon stands under the text.
                .padding(.leading, -Space.x6)
            } else if let icon {
                AgentMark(icon: icon, size: Size.smallIcon)
                    .foregroundStyle(theme.secondary)
            }
            if row.figure, let context = composer.context {
                ContextFigure(context: context, warns: row.warning, action: actions.compact)
                    // Beside the last button as they are beside each other.
                    .padding(.leading, -Space.x4)
            }
            if row.about > 0 {
                Text(composer.about.prefix(row.about).joined(separator: " · "))
                    .font(TextStyle.detail.font())
                    .foregroundStyle(theme.secondary)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
    }

    /// Its edge stands 10 from the panel's, as the row's foot does.
    private var sendButton: some View {
        let empty = composer.text.isEmpty && composer.attachments.isEmpty
        let stops = empty && composer.working
        let works = stops || !empty
        let words = stops ? lang.t("Stop", "停止") : lang.t("Send", "送信")
        return Button {
            (NSApp.keyWindow?.firstResponder as? ComposerText)?.finishComposing()
            actions.send()
        } label: {
            Group {
                if stops {
                    RoundedRectangle(cornerRadius: 3).frame(width: 10, height: 10)
                } else {
                    Icon(.arrowUp, size: Size.largeIcon)
                }
            }
            .foregroundStyle(works ? theme.onAccent : theme.tertiary)
            .frame(width: Size.tab, height: Size.tab)
            .background(
                works ? theme.accent : theme.fill, in: RoundedRectangle(cornerRadius: Radius.row))
        }
        .buttonStyle(.plain)
        .disabled(!works)
        .help(words)
        .accessibilityLabel(words)
    }

    private static func load(_ providers: [NSItemProvider]) async -> [ComposerDrop] {
        var drops: [ComposerDrop] = []
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                let url: URL? = await withCheckedContinuation { done in
                    _ = provider.loadObject(ofClass: URL.self) { url, _ in
                        done.resume(returning: url)
                    }
                }
                if let url { drops.append(.file(url)) }
            } else {
                let data: Data? = await withCheckedContinuation { done in
                    _ = provider.loadDataRepresentation(for: .image) { data, _ in
                        done.resume(returning: data)
                    }
                }
                if let png = data.flatMap(ComposerText.png) {
                    drops.append(.data(png, name: ComposerText.pictureName))
                }
            }
        }
        return drops
    }
}

/// What the row under the text has. Its parts go whole where there is little
/// room: what the agent says of itself, the words of a warning, the effort, the
/// agent's name and then its mark, and the figure of the context; the model
/// stays and is cut in its middle, but not below a few letters before those.
struct QuietRow: Hashable {
    var about: Int
    var warning = true
    var effort = true
    var agent = true
    var cut = false
    var mark = true
    var figure = true

    static func steps(of composer: DeskComposer) -> [QuietRow] {
        var steps = (0...composer.about.count).reversed().map { QuietRow(about: $0) }
        var row = QuietRow(about: 0)
        for part in [\QuietRow.warning, \.effort, \.agent] {
            row[keyPath: part] = false
            steps.append(row)
        }
        row.cut = true
        steps.append(row)
        for part in [\QuietRow.mark, \.figure] {
            row[keyPath: part] = false
            steps.append(row)
        }
        return steps
    }

    func shows(_ part: DeskStripPart) -> Bool {
        switch part {
        case .effort: effort
        case .agent: mark
        default: true
        }
    }
}

/// The agent, its model or its effort: what it is, and a click lists what else
/// it can be.
private struct RunButton: View {
    let item: DeskStripItem
    /// Not its mark alone.
    let named: Bool
    /// Its text may be cut, and there is no room for the arrow.
    let bare: Bool
    let action: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    /// About eight of a model's name, less than which tells nothing.
    private static let letters: CGFloat = 64

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x4) {
                if let icon = item.icon { AgentMark(icon: icon, size: Size.smallIcon) }
                if named || item.icon == nil {
                    Text(item.text)
                        .font(TextStyle.detail.font())
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: !bare, vertical: false)
                        .frame(idealWidth: bare ? Self.letters : nil, alignment: .leading)
                }
                if !bare {
                    Icon(.chevronDown, size: Size.smallIcon)
                        .foregroundStyle(theme.tertiary)
                }
            }
            .foregroundStyle(hovered ? theme.ink : theme.secondary)
            .padding(.horizontal, Space.x6)
            .frame(height: Size.tab)
            .background(
                hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.row)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 }
        .help(item.key.isEmpty ? words : "\(words)  \(item.key)")
        .accessibilityLabel(words)
        .accessibilityValue(item.text)
    }

    private var words: String {
        switch item.part {
        case .agent: lang.t("Change agent", "エージェントを変える")
        case .model: lang.t("Change model", "モデルを変える")
        case .effort: lang.t("Change effort", "エフォートを変える")
        case .machine, .worktree, .branch: lang.t("Machine", "マシン")
        }
    }
}

/// How full the agent's context is. Once it is nearly full a click writes the
/// command that shortens it, which stands there where there is room.
private struct ContextFigure: View {
    let context: DeskContextShown
    /// There is room for the words of its warning.
    let warns: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        if let warning = context.warning {
            Button(action: action) {
                face(warns ? warning : context.figure)
            }
            .buttonStyle(.plain)
            .focusable(false)
            .onHover { hovered = $0 }
            .help(context.key.isEmpty ? context.detail : "\(context.detail)  \(context.key)")
            .accessibilityLabel(warning)
        } else {
            words(context.figure)
                .foregroundStyle(theme.secondary)
                .padding(.horizontal, Space.x6)
                .help(context.detail)
        }
    }

    private func words(_ text: String) -> some View {
        Text(text).font(TextStyle.detail.font()).monospacedDigit().lineLimit(1).fixedSize()
    }

    private func face(_ text: String) -> some View {
        HStack(spacing: Space.x4) {
            Icon(.gauge, size: Size.smallIcon).foregroundStyle(theme.attention)
            words(text).foregroundStyle(theme.modeProgram.ground)
        }
        .padding(.horizontal, Space.x6)
        .frame(height: Size.tab)
        .background(hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.row))
        .contentShape(Rectangle())
    }
}

/// What the text so far may become, over the composer: the agent's commands
/// or files of the session's folder.
private struct OffersView: View {
    let offers: DeskOffers
    let onPick: (Int) -> Void
    @Environment(\.theme) private var theme

    private static let shown = 8

    var body: some View {
        // The details begin at one place, right of the longest name.
        let names = offers.rows.map { row in
            (row.text as NSString).size(withAttributes: [
                .font: NSFont.systemFont(ofSize: TextStyle.name.size, weight: .semibold)
            ]).width
        }
        let width =
            offers.rows.contains { !$0.detail.isEmpty }
            ? min(260, ceil(names.max() ?? 0) + 1) : nil
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(offers.rows.indices, id: \.self) { index in
                        OfferRow(
                            row: offers.rows[index], chosen: index == Int(offers.chosen),
                            name: width
                        ) { onPick(index) }
                    }
                }
                .padding(Space.x6)
            }
            .scrollIndicators(.never)
            .frame(
                height: CGFloat(min(Self.shown, offers.rows.count)) * Size.row + Space.x6 * 2
            )
            .onAppear { scroll.scrollTo(Int(offers.chosen)) }
            .onChange(of: offers) { scroll.scrollTo(Int(offers.chosen)) }
        }
        .panel(floats: true)
        .accessibilityElement(children: .contain)
    }
}

private struct OfferRow: View {
    let row: DeskPickerRow
    let chosen: Bool
    /// The width of the names; none when they have the whole row.
    let name: CGFloat?
    let pick: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        Button(action: pick) {
            HStack(spacing: Space.x10) {
                if let icon = row.icon {
                    Icon(icon)
                        .foregroundStyle(chosen ? theme.ink : theme.secondary)
                }
                Text(row.shown(ink: theme.ink, quiet: theme.secondary))
                    .font(TextStyle.name.font())
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(width: name.map { max(132, $0) }, alignment: .leading)
                Text(row.detail)
                    .font(TextStyle.detail.font())
                    .foregroundStyle(theme.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .rowFace(selected: hovered, chosen: chosen)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}
