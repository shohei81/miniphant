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
    let offer: (Int) -> Void
    /// Sends, or stops the agent.
    let send: () -> Void
    /// Lets the user choose files.
    /// Nil where words are all that can be sent.
    let attach: (() -> Void)?
    let detach: (Int) -> Void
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
            if !composer.attachments.isEmpty { chips.padding(.bottom, Space.x4) }
            ComposerField(
                composer: composer, focused: focused,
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
        .overlay {
            if targeted {
                RoundedRectangle(cornerRadius: Radius.panel).strokeBorder(theme.accent)
            }
        }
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

    private var chips: some View {
        ChipFlow {
            ForEach(composer.attachments.indices, id: \.self) { index in
                HStack(spacing: Space.x6) {
                    Icon(fileIcon(path: composer.attachments[index]))
                        .foregroundStyle(theme.secondary)
                    Text(composer.attachments[index])
                        .font(TextStyle.body.font())
                        .foregroundStyle(theme.ink)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Button {
                        actions.detach(index)
                    } label: {
                        Icon(.x, size: Size.smallIcon)
                            .foregroundStyle(theme.secondary)
                            .frame(width: Space.x20, height: Space.x20)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(
                        lang.t(
                            "Remove \(composer.attachments[index])",
                            "\(composer.attachments[index])を外す"))
                }
                .padding(.leading, Space.x8)
                .padding(.trailing, Space.x4)
                .frame(height: Size.tab)
                .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.row))
            }
        }
    }

    private var quiet: some View {
        HStack(spacing: Space.x6) {
            if let icon {
                AgentMark(icon: icon, size: Size.smallIcon)
                    .foregroundStyle(theme.secondary)
            }
            Text(composer.about.joined(separator: " · "))
                .font(TextStyle.detail.font())
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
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

    /// Its edge stands 10 from the panel's, as the row's foot does.
    private var sendButton: some View {
        let empty = composer.text.isEmpty && composer.attachments.isEmpty
        let stops = empty && composer.working
        let words = stops ? lang.t("Stop", "停止") : lang.t("Send", "送信")
        return Button(action: actions.send) {
            Icon(stops ? .stop : .arrowUp, size: Size.largeIcon)
                .foregroundStyle(empty ? (stops ? theme.ink : theme.tertiary) : theme.onAccent)
                .frame(width: Size.tab, height: Size.tab)
                .background(
                    empty ? theme.fill : theme.accent,
                    in: RoundedRectangle(cornerRadius: Radius.row))
        }
        .buttonStyle(.plain)
        .disabled(empty && !stops)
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

/// Chips beside each other, going on in the next line when one is full.
private struct ChipFlow: Layout {
    private func places(_ subviews: Subviews, width: CGFloat) -> (points: [CGPoint], size: CGSize) {
        var points: [CGPoint] = []
        var at = CGPoint.zero
        var bottom: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.init(width: min(260, width), height: nil))
            if at.x > 0, at.x + size.width > width {
                at = CGPoint(x: 0, y: bottom + Space.x6)
            }
            points.append(at)
            at.x += size.width + Space.x6
            bottom = max(bottom, at.y + size.height)
        }
        return (points, CGSize(width: width, height: bottom))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        places(subviews, width: proposal.width ?? 600).size
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (subview, point) in zip(subviews, places(subviews, width: bounds.width).points) {
            subview.place(
                at: CGPoint(x: bounds.minX + point.x, y: bounds.minY + point.y),
                proposal: .init(width: min(260, bounds.width), height: nil))
        }
    }
}
