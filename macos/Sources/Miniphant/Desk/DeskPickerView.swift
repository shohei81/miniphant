import ConnectionRules
import MphantFFI
import SwiftUI

/// The picker with what its buttons do, over everything or in the window it is
/// for.
struct WindowPicker: View {
    let model: AppModel
    let picker: DeskPicker
    /// The window that was just split off; none for all of the app's.
    var place: CGRect?

    var body: some View {
        let desk = model.desk
        DeskPickerView(
            picker: picker, place: place, said: desk.shown.status.message, onType: desk.typed,
            onPick: { desk.click(.pick(index: UInt32($0))) },
            onAway: { desk.click(.away) },
            onConnect: { desk.click(.connect(answer: $0)) },
            onStrip: { desk.click(.strip(part: $0)) }, looks: model.findsNearby,
            access: model.nearbyAccess,
            onLook: {
                desk.click(.away)
                model.settings = .permissions
            }
        )
    }
}

/// The picker over the windows: a field for the query, and what it finds.
/// The desk moves the choice; a click takes a row, one beside the panel
/// closes it.
struct DeskPickerView: View {
    let picker: DeskPicker
    let place: CGRect?
    /// The last message, which may stand below the list, too.
    let said: DeskMessage?
    let onType: (String) -> Void
    let onPick: (Int) -> Void
    let onAway: () -> Void
    let onConnect: (DeskConnectAnswer) -> Void
    let onStrip: (DeskStripPart) -> Void
    /// Machines nearby are looked for at all; if not, what leads to the switch.
    let looks: Bool
    /// Whether macOS lets the app look for them.
    let access: LocalNetworkAccess
    let onLook: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    private static let width: CGFloat = 640
    private static let rows = 12
    /// The list of a new session keeps this room, so that what stands under it
    /// does not move.
    private static let held: CGFloat = 8 * Size.row + 2 * Space.x6

    /// Less in a low window, where what stands under it comes first.
    private func held(in height: CGFloat) -> CGFloat {
        min(Self.held, max(3 * Size.row, height * 0.86 - 190))
    }

    var body: some View {
        GeometryReader { area in
            let place = place ?? CGRect(origin: .zero, size: area.size)
            let side = self.place == nil ? Space.x24 : Space.x12
            let width = min(Self.width, max(0, place.width - side * 2))
            ZStack(alignment: .topLeading) {
                Color.clear
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onAway)
                    .accessibilityHidden(true)
                panel(CGSize(width: width, height: place.height))
                    .frame(width: width)
                    // Its top stays while the list under it grows and shrinks.
                    .offset(
                        x: place.minX + ((place.width - width) / 2).rounded(),
                        y: place.minY + max(side, (place.height * 0.14).rounded()))
            }
        }
    }

    /// It is the line after `:`, typed in the terminals' font.
    private var isLine: Bool { !picker.prefix.isEmpty }

    private func panel(_ room: CGSize) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(picker.title)
                .text(.label, .semibold)
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .padding(.horizontal, Space.x16)
                .padding(.top, Space.x12)
                .accessibilityAddTraits(.isHeader)
            if let connect = picker.connect, connect.state != .connecting {
                ConnectView(connect: connect, answer: onConnect)
            } else {
                choices(room)
            }
        }
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(picker.title)
        .accessibilityAddTraits(.isModal)
    }

    private func choices(_ room: CGSize) -> some View {
        let height = room.height
        return VStack(alignment: .leading, spacing: 0) {
            query
                .padding(.horizontal, Space.x16)
                .frame(height: Size.query)
            if !picker.rows.isEmpty || picker.looking != nil {
                Line()
                list(room)
            } else if !picker.busy, !picker.query.isEmpty,
                // A footnote says that something may have been missed.
                picker.footnote.isEmpty || !picker.strip.isEmpty
            {
                Line()
                Text(lang.t("Nothing found", "見つかりません"))
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .padding(.horizontal, Space.x16)
                    .frame(height: Size.query)
                    .frame(
                        height: picker.strip.isEmpty ? nil : held(in: height), alignment: .top)
            } else if !picker.strip.isEmpty {
                Line()
                Color.clear.frame(height: held(in: height))
            }
            if !picker.strip.isEmpty {
                Line()
                strip(picker.strip)
                    .frame(height: 44)
            }
            if !picker.tree.isEmpty {
                strip(picker.tree)
                    .padding(.top, -Space.x6)
                    .padding(.bottom, Space.x6)
            }
            if !picker.footnote.isEmpty {
                footnote
                    .padding(.horizontal, Space.x16)
                    .padding(.top, picker.tree.isEmpty ? Space.x4 : 0)
                    .padding(.bottom, Space.x12)
            }
        }
    }

    @ViewBuilder private var footnote: some View {
        let text = DetailText(picker.footnote).fixedSize(horizontal: false, vertical: true)
        if let said, said.text == picker.footnote, !said.keys.isEmpty {
            ViewThatFits(in: .horizontal) {
                KeyedText(text: said.text, keys: said.keys).foregroundStyle(theme.secondary)
                text
            }
        } else {
            text
        }
    }

    /// What will be started, each with its key.
    private func strip(_ items: [DeskStripItem]) -> some View {
        HStack(spacing: Space.x4) {
            ForEach(items, id: \.part) { item in
                Button {
                    onStrip(item.part)
                } label: {
                    HStack(spacing: Space.x6) {
                        KeyLabel(keys: item.key, raised: item.open)
                        if let on = item.on { TickBox(on: on) }
                        if let icon = item.icon {
                            AgentMark(icon: icon, size: Size.smallIcon)
                                .foregroundStyle(theme.secondary)
                        }
                        Text(item.text)
                            .font(TextStyle.body.font())
                            .lineLimit(1)
                    }
                    .padding(.horizontal, Space.x8)
                    .frame(height: Size.row)
                    .background(
                        item.open ? theme.fill : .clear,
                        in: RoundedRectangle(cornerRadius: Radius.row)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusable(false)
                .accessibilityAddTraits(item.open ? .isSelected : [])
                .accessibilityAddTraits(item.on == nil ? [] : .isToggle)
                .accessibilityValue(
                    item.on.map { $0 ? lang.t("On", "オン") : lang.t("Off", "オフ") } ?? "")
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.x8)
    }

    private var query: some View {
        HStack(spacing: Space.x8) {
            if isLine {
                // Right before the text, which keeps its rail.
                Text(picker.prefix)
                    .font(Font(theme.mono.sized(TextStyle.body.size).font()))
                    .foregroundStyle(theme.secondary)
                    .frame(width: Size.icon, alignment: .trailing)
                    .offset(x: Space.x8)
            } else {
                Icon(.search).foregroundStyle(theme.tertiary)
            }
            DeskField(
                text: picker.query, ghost: picker.ghost, placeholder: picker.placeholder,
                mono: isLine ? theme.mono.sized(TextStyle.body.size) : nil,
                label: picker.title, onType: onType)
            Spinner()
                .opacity(picker.busy ? 1 : 0)
                .accessibilityHidden(!picker.busy)
        }
    }

    private func list(_ room: CGSize) -> some View {
        let height = room.height
        let marked = picker.rows.contains { $0.status != nil }
        let numbers = picker.rows.compactMap(\.number?.count).max() ?? 0
        let iconed = picker.rows.contains { $0.icon != nil }
        let ticked = picker.rows.contains { $0.current || $0.action != nil }
        let connecting = picker.connect?.state == .connecting
        let whole = contentHeight
        return ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let looking = picker.looking {
                        LookingRow(row: looking, looks: looks, access: access, onLook: onLook)
                    }
                    ForEach(picker.rows.indices, id: \.self) { index in
                        let row = picker.rows[index]
                        let chosen = index == Int(picker.chosen)
                        if let group = group(before: index) {
                            GroupName(name: group, first: index == 0 && picker.looking == nil)
                        }
                        PickerRowView(
                            row: row, chosen: chosen, marked: marked, ticked: ticked,
                            iconed: iconed, numbers: numbers, width: room.width,
                            connecting: chosen && connecting
                        ) {
                            onPick(index)
                        }
                        .equatable()
                    }
                }
                .padding(.vertical, Space.x6)
            }
            .scrollIndicators(.never)
            .frame(
                height: picker.strip.isEmpty
                    ? min(
                        whole, CGFloat(Self.rows) * Size.row + Space.x6 * 2,
                        // Room for the panel's head and the space around it.
                        max(3 * Size.row, height * 0.86 - 150)) : held(in: height)
            )
            .onAppear { scroll.scrollTo(Int(picker.chosen)) }
            .onChange(of: picker.chosen) { _, chosen in scroll.scrollTo(Int(chosen)) }
            .onChange(of: picker.query) { scroll.scrollTo(Int(picker.chosen)) }
        }
    }

    /// The group that begins with a row, if one does.
    private func group(before index: Int) -> String? {
        let group = picker.rows[index].group
        let last = index > 0 ? picker.rows[index - 1].group : picker.looking?.group ?? ""
        return group.isEmpty || group == last ? nil : group
    }

    private var contentHeight: CGFloat {
        let names = picker.rows.indices.filter { group(before: $0) != nil }.count
        var height = CGFloat(picker.rows.count) * Size.row + CGFloat(names) * GroupName.height
        if picker.looking != nil { height += LookingRow.height }
        // The first name of all stands closer to the line.
        if names > 0, picker.looking == nil { height += GroupName.firstHeight - GroupName.height }
        return height + Space.x6 * 2
    }
}

/// A box to tick, for what is on or off.
private struct TickBox: View {
    let on: Bool
    @Environment(\.theme) private var theme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.small)
        Icon(.check, size: 10)
            .foregroundStyle(theme.onAccent)
            .opacity(on ? 1 : 0)
            .frame(width: Space.x14, height: Space.x14)
            .background(on ? theme.accent : .clear, in: shape)
            .overlay(shape.strokeBorder(on ? .clear : theme.tertiary, lineWidth: Size.line))
            .accessibilityHidden(true)
    }
}

/// What a few rows have in common.
private struct GroupName: View {
    static let height: CGFloat = 32
    static let firstHeight: CGFloat = 24

    let name: String
    let first: Bool
    @Environment(\.theme) private var theme

    var body: some View {
        Text(name)
            .text(.label)
            .foregroundStyle(theme.tertiary)
            .lineLimit(1)
            .padding(.horizontal, Space.x16)
            .padding(.bottom, Space.x4)
            .frame(height: first ? Self.firstHeight : Self.height, alignment: .bottomLeading)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Machines nearby are looked for, unless macOS keeps the app from it.
private struct LookingRow: View {
    static let height = GroupName.firstHeight + 2 * Size.row

    let row: DeskPickerRow
    let looks: Bool
    let access: LocalNetworkAccess
    let onLook: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            GroupName(name: row.group, first: true)
            HStack(spacing: Space.x8) {
                if looks {
                    Spinner().frame(width: Size.icon)
                } else {
                    Icon(.radio).foregroundStyle(theme.tertiary)
                }
                Text(
                    looks
                        ? row.text
                        : lang.t("Find devices nearby is off", "「近くのデバイスを探す」はオフです")
                )
                .text(.name)
                .foregroundStyle(theme.secondary)
            }
            .padding(.horizontal, Space.x16)
            .frame(height: Size.row)
            Group {
                if !looks {
                    Button(action: onLook) {
                        Text(lang.t("Settings › Permissions", "「設定」›「権限」"))
                            .text(.detail)
                            .foregroundStyle(theme.accent)
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                } else if access == .denied {
                    Button(action: LocalNetwork.openSettings) {
                        Text(
                            lang.t(
                                "Miniphant needs Local Network in System Settings › Privacy & Security.",
                                "「システム設定」›「プライバシーとセキュリティ」›「ローカルネットワーク」でMiniphantを許可してください。"
                            )
                        )
                        .text(.detail)
                        .foregroundStyle(theme.accent)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                } else if let asked = access.sentence(japanese: lang == .ja) {
                    Text(asked)
                        .text(.detail)
                        .foregroundStyle(theme.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                } else {
                    Color.clear
                }
            }
            .padding(.leading, Space.x16 + Size.icon + Space.x8)
            .padding(.trailing, Space.x16)
            .frame(height: Size.row, alignment: .top)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct PickerRowView: View, Equatable {
    let row: DeskPickerRow
    let chosen: Bool
    /// Some row has a status: every row keeps the place of its mark.
    let marked: Bool
    /// Some row is the one in force, or needs something first: every row keeps
    /// the place of its tick.
    let ticked: Bool
    /// Some row has an icon: the names of all stand on one rail.
    let iconed: Bool
    /// The digits of the longest number of a session: they stand in a column.
    let numbers: Int
    /// Of the panel. In a narrow one the names come first.
    let width: CGFloat
    /// This machine is being added.
    let connecting: Bool
    let pick: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    private static let roomy: CGFloat = 480

    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.row == b.row && a.chosen == b.chosen && a.marked == b.marked && a.ticked == b.ticked
            && a.iconed == b.iconed && a.numbers == b.numbers && a.width == b.width
            && a.connecting == b.connecting
    }

    var body: some View {
        Button(action: pick) {
            HStack(spacing: Space.x8) {
                if connecting {
                    Spinner().frame(width: Size.icon)
                } else if let icon = row.icon {
                    AgentMark(icon: icon)
                        .foregroundStyle(
                            chosen ? theme.ink : row.quiet ? theme.tertiary : theme.secondary)
                } else if iconed {
                    Color.clear.frame(width: Size.icon, height: Size.icon)
                }
                if numbers > 0 {
                    Text(row.number ?? "")
                        .font(TextStyle.name.font())
                        .monospacedDigit()
                        .foregroundStyle(chosen ? theme.secondary : theme.tertiary)
                        .frame(width: CGFloat(numbers) * 9, alignment: .trailing)
                }
                HStack(spacing: Space.x8) {
                    Text(
                        row.shown(
                            ink: row.quiet && !chosen ? theme.tertiary : theme.ink,
                            quiet: theme.secondary)
                    )
                    .font(TextStyle.name.font())
                    .monospacedDigit()
                    .lineLimit(1)
                    .truncationMode(row.prose || numbers > 0 ? .tail : .middle)
                    // Why it cannot be used yet stands beside its name.
                    if row.action != nil {
                        Text(row.detail)
                            .font(TextStyle.detail.font())
                            .foregroundStyle(chosen ? theme.secondary : theme.tertiary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                let aside = row.action ?? row.detail
                // A session's folder is mostly its name once more.
                if !aside.isEmpty, row.number == nil || width >= Self.roomy {
                    AtMost(width: min(260, width * 0.4)) {
                        Text(aside)
                            .font(TextStyle.detail.font())
                            .foregroundStyle(chosen ? theme.secondary : theme.tertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    .layoutPriority(1)
                }
                if !row.keys.isEmpty, width >= Self.roomy * 0.6 {
                    KeyLabel(keys: row.keys, raised: chosen)
                }
                if marked { MarkView(mark: Mark(row.status)) }
                if ticked {
                    Group {
                        if row.action != nil, chosen {
                            KeyLabel(keys: "⏎", raised: true)
                        } else if row.current {
                            Icon(.check).foregroundStyle(theme.secondary)
                                .accessibilityLabel(lang.t("Chosen", "選択中"))
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: Space.x24, alignment: .trailing)
                }
            }
            .frame(height: Size.row)
            .rowFace(selected: hovered, chosen: chosen)
        }
        .buttonStyle(.plain)
        .padding(.horizontal, Space.x6)
        .onHover { hovered = $0 }
        .accessibilityLabel(
            [row.number ?? "", row.text, row.detail, KeyText.words(row.keys, lang)]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
        .accessibilityValue(Mark(row.status).label(in: lang))
        .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
    }
}

extension DeskPickerRow {
    /// The letters that matched stand out of the others, by weight and level.
    func shown(ink: Color, quiet: Color) -> AttributedString {
        guard !matched.isEmpty else {
            var plain = AttributedString(text)
            plain.foregroundColor = ink
            return plain
        }
        let matched = Set(matched.map(Int.init))
        var shown = AttributedString()
        var part = ""
        var strong = matched.contains(0)
        func end() {
            var run = AttributedString(part)
            run.foregroundColor = strong ? ink : quiet
            if strong { run.font = TextStyle.name.font(.semibold) }
            shown += run
            part = ""
        }
        for (index, character) in text.enumerated() {
            if matched.contains(index) != strong {
                end()
                strong.toggle()
            }
            part.append(character)
        }
        end()
        return shown
    }
}

/// As wide as its content, up to a limit.
private struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews[0].sizeThatFits(
            .init(width: min(width, proposal.width ?? width), height: proposal.height))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        subviews[0].place(at: bounds.origin, proposal: .init(bounds.size))
    }
}

extension Mark {
    /// As the sidebar marks a session.
    init(_ status: DeskStatus?) {
        switch status {
        case .working: self = .working
        case .blocked: self = .attention
        case .done: self = .unseen
        case .idle, .unknown, nil: self = .none
        }
    }
}
