import MphantFFI
import Observation
import SwiftUI

// A page of rows in cards, as the settings and the first start have them. What
// a row says and does is data, so that the keyboard and the pointer do the
// same: `j` and `k` go from row to row, `h` and `l` change what a row is set
// to, Enter does what it is for, `x` takes a change back.

/// Rows that belong together, in one card.
struct RowSection: Identifiable {
    let id: String
    var title = ""
    /// The app's mark over the first card, with these words under it.
    var hero: String?
    /// In words under the title of the page, before any card.
    var intro: String?
    var rows: [PageRow]
    /// Under the card.
    var note: String?
    /// What went wrong with one of them.
    var problem: String?
}

struct PageRow: Identifiable {
    let id: String
    var icon: String
    let title: String
    var detail: String?
    /// The second line is a path.
    var isPath = false
    /// The second line says what is wrong.
    var failed = false
    /// Adds something, in the accent.
    var adds = false
    /// Nothing can be done with it yet, or now.
    var off = false
    /// Keys that do the same, beside the control.
    var hint: String?
    /// Colours in small, before the control.
    var swatches: [DeskSwatch] = []
    var control = RowControl.none
    /// Something is under way.
    var busy = false
    /// Plays what is chosen.
    var play: (() -> Void)?
    /// Takes the change back; only there when there is one.
    var reset: (() -> Void)?
    /// It can have a reset, and keeps the place of it.
    var mayReset = false

    /// It does one thing, which a click anywhere on it does. Beside segments or a
    /// slider a click means nothing: it must not turn to the next of them.
    var acts: Bool {
        switch control {
        case .toggle, .list, .button, .both, .leads, .keys, .key: !off && !busy
        case .none, .value, .code, .choice, .tiles, .slider, .stepper: false
        }
    }
}

enum RowControl {
    case none
    /// Something to read.
    case value(String)
    case toggle(Bool, set: (Bool) -> Void)
    /// A few, all of them on show.
    case choice(String, among: [RowChoice], set: (String) -> Void)
    /// The same as tiles over the whole width.
    case tiles(ThemeChoice, set: (ThemeChoice) -> Void)
    case slider(RowNumber, set: (Double) -> Void)
    case stepper(RowNumber, set: (Double) -> Void)
    /// Opens a list.
    case list(shown: String, RowList)
    case button(String, danger: Bool = false, action: () -> Void)
    /// A value, and a button beside it.
    case both(String, String, action: () -> Void)
    /// Leads to a page of its own, or a panel.
    case leads(String?, action: () -> Void)
    /// Does what the keys in it do.
    case keys(String, action: () -> Void)
    /// An address as a code for a phone's camera.
    case code(String)
    /// A key that is pressed to choose it.
    case key(String, set: (DeskKey) -> Void)

    /// Of a row that runs a command: its keys, or the mark of a row that leads
    /// somewhere when it has none.
    static func runs(_ keys: String?, action: @escaping () -> Void) -> RowControl {
        guard let keys, !keys.isEmpty else { return .leads(nil, action: action) }
        return .keys(keys, action: action)
    }
}

struct RowChoice: Equatable {
    let value: String
    let title: String
}

struct RowNumber: Equatable {
    let value: Double
    let least: Double
    let most: Double
    let step: Double
    let shown: String

    /// One step up or down, on the grid of the steps.
    func moved(by steps: Double) -> Double {
        let at = ((value - least) / step).rounded() + steps
        return min(most, max(least, least + at * step))
    }
}

/// The choices behind a row that has too many to show them.
struct RowList {
    struct Item {
        let value: String
        let title: String
        var icon: String?
        /// Its colours.
        var swatch: DeskSwatch?
        var detail = ""
        /// In symbols.
        var keys: String?
        /// A line before it.
        var parted = false
    }

    let items: [Item]
    let chosen: String?
    /// Runs with each item the user comes to, and with `nil` when it is as it
    /// was again.
    var preview: ((String?) -> Void)?
    let choose: (String) -> Void
}

/// The keyboard on a page of rows, and what is open on it.
@MainActor
@Observable
final class RowPage {
    /// The row that has the keyboard.
    private(set) var cursor: String?
    /// The row whose list is open, and the item that is chosen in it.
    private(set) var open: (row: String, item: Int)?
    /// The row that waits for a key.
    private(set) var awaiting: String?
    /// Counts up when the cursor went somewhere by key, to scroll there.
    private(set) var moves = 0

    @ObservationIgnored let scroller = Scroller()
    /// Read whenever they are drawn or worked, so they are never old.
    @ObservationIgnored private let read: () -> [RowSection]

    init(_ sections: @escaping () -> [RowSection]) { read = sections }

    var sections: [RowSection] { read() }

    private var rows: [PageRow] { Self.rows(of: sections) }

    /// Those that can be used.
    private static func rows(of sections: [RowSection]) -> [PageRow] {
        sections.flatMap(\.rows).filter { !$0.off }
    }

    /// The list that is open, as it is now.
    var list: RowList? {
        guard let open, case .list(_, let list) = row(open.row)?.control else { return nil }
        return list
    }

    /// The colours of the whole window are being tried.
    var previews: Bool { list?.preview != nil }

    private func row(_ id: String) -> PageRow? { rows.first { $0.id == id } }

    /// Where the keyboard is: the row it was left on, else the first.
    var here: String? { here(in: sections) }

    /// The same on the page as it was read already.
    func here(in sections: [RowSection]) -> String? {
        let left = cursor.flatMap { at in
            sections.contains { $0.rows.contains { $0.id == at } } ? at : nil
        }
        return left ?? Self.rows(of: sections).first?.id
    }

    /// Another page is on show: from its first row, or this one.
    func reset(to row: String? = nil) {
        close()
        cursor = row
    }

    /// Leaves everything that is open as it was.
    func close() {
        if open != nil { list?.preview?(nil) }
        open = nil
        awaiting = nil
    }

    /// Whether the key meant something here.
    func press(_ key: DeskKey) -> Bool {
        if let awaiting {
            guard case .key(_, let set) = row(awaiting)?.control else {
                self.awaiting = nil
                return true
            }
            self.awaiting = nil
            if key.code != .esc { set(key) }
            return true
        }
        if open != nil { return pressInList(key) }
        guard !key.cmd, !key.alt else { return false }
        switch (key.code, key.ctrl) {
        case (.char("j"), false), (.down, false), (.char("n"), true), (.char("j"), true): move(1)
        case (.char("k"), false), (.up, false), (.char("p"), true), (.char("k"), true): move(-1)
        case (.char("G"), false), (.end, false): move(.max)
        case (.char("g"), false), (.home, false): move(.min)
        case (.char("d"), true), (.pageDown, _): scroller.scroll(by: scroller.half)
        case (.char("u"), true), (.pageUp, _): scroller.scroll(by: -scroller.half)
        case (.char("l"), false), (.right, false): return change(1)
        case (.char("h"), false), (.left, false): return change(-1)
        case (.char("x"), false): here.flatMap(row)?.reset?()
        case (.char("p"), false): here.flatMap(row)?.play?()
        case (.enter, _): here.flatMap(row).map(act)
        default: return false
        }
        return true
    }

    /// What the row was for is done: on to the next one, though that may be of
    /// use only in a moment.
    func pass(_ row: String) {
        let all = sections.flatMap(\.rows)
        guard here == row, open == nil, awaiting == nil,
            let at = all.firstIndex(where: { $0.id == row }), at + 1 < all.count
        else { return }
        cursor = all[at + 1].id
        moves += 1
    }

    private func move(_ by: Int) {
        let here = here
        // From one that cannot be used, too.
        let rows = sections.flatMap(\.rows).filter { !$0.off || $0.id == here }
        guard let at = rows.firstIndex(where: { $0.id == here }) else { return }
        cursor = rows[min(max(0, at.addingReportingOverflow(by).partialValue), rows.count - 1)].id
        if by == .max { cursor = rows.last?.id }
        if by == .min { cursor = rows.first?.id }
        moves += 1
    }

    /// Whether the row is one whose value goes up and down.
    private func change(_ by: Int) -> Bool {
        guard let row = here.flatMap(row), !row.busy else { return false }
        switch row.control {
        case .toggle(let on, let set):
            if on != (by > 0) { set(by > 0) }
        case .choice(let value, let among, let set):
            guard let at = among.firstIndex(where: { $0.value == value }),
                among.indices ~= at + by
            else { break }
            set(among[at + by].value)
        case .tiles(let theme, let set):
            let all = ThemeChoice.allCases
            guard let at = all.firstIndex(of: theme), all.indices ~= at + by else { break }
            set(all[at + by])
        case .slider(let number, let set), .stepper(let number, let set):
            let next = number.moved(by: Double(by))
            if next != number.value { set(next) }
        case .list, .leads:
            guard by > 0 else { return false }
            act(row)
        case .none, .value, .code, .button, .both, .keys, .key: return false
        }
        return true
    }

    /// What a row is for, by Enter or a click on it.
    func act(_ row: PageRow) {
        guard !row.off, !row.busy else { return }
        cursor = row.id
        switch row.control {
        case .toggle(let on, let set): set(!on)
        case .choice(let value, let among, let set):
            let at = among.firstIndex { $0.value == value } ?? -1
            if !among.isEmpty { set(among[(at + 1) % among.count].value) }
        case .tiles(let theme, let set):
            let all = ThemeChoice.allCases
            set(all[((all.firstIndex(of: theme) ?? -1) + 1) % all.count])
        case .list(_, let list):
            guard !list.items.isEmpty else { return }
            open = (row.id, list.items.firstIndex { $0.value == list.chosen } ?? 0)
        case .button(_, _, let action), .both(_, _, let action), .leads(_, let action),
            .keys(_, let action):
            action()
        case .key: awaiting = row.id
        case .none, .value, .code, .slider, .stepper: break
        }
    }

    // MARK: - The open list

    private func pressInList(_ key: DeskKey) -> Bool {
        guard let list, let open, !list.items.isEmpty else {
            self.open = nil
            return true
        }
        switch (key.code, key.ctrl) {
        case (.char("j"), _), (.down, _), (.char("n"), true): choose(open.item + 1)
        case (.char("k"), _), (.up, _), (.char("p"), true): choose(open.item - 1)
        case (.char("d"), true), (.pageDown, _): choose(open.item + 6)
        case (.char("u"), true), (.pageUp, _): choose(open.item - 6)
        case (.char("G"), false), (.end, _): choose(list.items.count - 1)
        case (.char("g"), false), (.home, _): choose(0)
        case (.enter, _), (.char("l"), false), (.right, _): take(open.item)
        case (.esc, _), (.char("h"), false), (.left, _), (.char("q"), false): close()
        default: break
        }
        // Nothing behind it is worked meanwhile.
        return true
    }

    /// Goes to an item of the open list, which may show what it is like.
    func choose(_ index: Int) {
        guard let list, let open else { return }
        let index = min(max(0, index), list.items.count - 1)
        guard index != open.item else { return }
        self.open = (open.row, index)
        list.preview?(list.items[index].value)
    }

    func take(_ index: Int) {
        guard let list, list.items.indices ~= index else { return }
        open = nil
        list.choose(list.items[index].value)
    }
}

// MARK: - Drawn

/// The cards of a page. `active` while the page has the keyboard.
struct RowPageView: View {
    let page: RowPage
    let active: Bool
    @ViewState private var places = Places()
    /// Where the row is whose list is open.
    @ViewState private var opened: CGRect?

    /// From the top of the page. Not observed: only a key or a list asks.
    private final class Places {
        var frames: [String: CGRect] = [:]
    }

    private static let space = "rows"

    var body: some View {
        // Read once: a page gathers what its rows say from the whole app.
        let sections = page.sections
        let here = page.here(in: sections)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(sections) { section($0, first: $0.id == sections.first?.id, here: here) }
            }
            .coordinateSpace(.named(Self.space))
            .padding(.bottom, Space.x24)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(ScrollerProbe(scroller: page.scroller))
        }
        .scrollIndicators(.never)
        .clipped()
        .onChange(of: page.moves) {
            guard let here, let frame = places.frames[here] else { return }
            // The first row brings the page's head with it, each other one what
            // it stands under.
            let first = sections.flatMap(\.rows).first { !$0.off }?.id == here
            page.scroller.show(
                from: first ? 0 : frame.minY - Size.row, to: frame.maxY + Space.x24)
        }
        .overlay(alignment: .topLeading) {
            GeometryReader { area in
                if let open = page.open, let list = page.list {
                    ZStack(alignment: .topTrailing) {
                        // A click beside it closes it.
                        Color.clear.contentShape(Rectangle())
                            .onTapGesture { page.close() }
                            .accessibilityHidden(true)
                        RowListView(
                            list: list, chosen: open.item, room: area.size.height,
                            onChoose: page.choose, onTake: page.take
                        )
                        .offset(
                            x: -Space.x16,
                            y: RowListView.top(
                                of: list,
                                beside: (places.frames[open.row] ?? .zero)
                                    .offsetBy(dx: 0, dy: -page.scroller.offset),
                                in: area.size.height))
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func section(_ section: RowSection, first: Bool, here: String?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let intro = section.intro {
                Intro(text: intro)
            }
            if let hero = section.hero {
                Hero(detail: hero)
            }
            if !section.title.isEmpty {
                DetailText(section.title, style: .label)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, first && section.intro == nil ? Space.x20 : Space.x24)
                    .padding(.bottom, Space.x8)
            } else if !section.rows.isEmpty {
                Color.clear.frame(height: first ? Space.x20 : Space.x24)
            }
            if case .tiles(let theme, let set)? = section.rows.first?.control {
                let row = section.rows[0]
                ThemeTiles(choice: Binding(get: { theme }, set: set))
                    .disabled(row.off)
                    .padding(Space.x6)
                    .background { TilesGround(shown: active && here == row.id) }
                    .padding(-Space.x6)
                    .placed(in: Self.space) { places.frames[row.id] = $0 }
            } else if !section.rows.isEmpty {
                SettingsGroup {
                    ForEach(section.rows) { row in
                        RowView(
                            row: row,
                            here: active && page.open == nil && here == row.id
                                || page.open?.row == row.id,
                            awaiting: page.awaiting == row.id
                        ) { page.act(row) }
                        .placed(in: Self.space) { places.frames[row.id] = $0 }
                    }
                }
            }
            if let note = section.note {
                DetailText(note)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Space.x8)
            }
            if let problem = section.problem {
                ErrorLine(message: problem)
                    .padding(.top, Space.x8)
            }
        }
    }

    private struct TilesGround: View {
        let shown: Bool
        @Environment(\.theme) private var theme

        var body: some View {
            RoundedRectangle(cornerRadius: Radius.panel)
                .fill(shown ? theme.pressed : .clear)
        }
    }

    private struct Hero: View {
        let detail: String
        @Environment(\.theme) private var theme

        var body: some View {
            VStack(spacing: Space.x12) {
                Icon(.miniphant, size: 72)
                VStack(spacing: 0) {
                    Text("Miniphant").text(.title, .semibold)
                    DetailText(detail)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.top, Space.x24)
        }
    }

    private struct Intro: View {
        let text: String
        @Environment(\.theme) private var theme

        var body: some View {
            Text(text)
                .text(.name)
                .foregroundStyle(theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, Space.x8)
        }
    }
}

private struct RowView: View {
    let row: PageRow
    let here: Bool
    let awaiting: Bool
    let act: () -> Void
    @Environment(\.theme) private var theme
    @Environment(\.appLanguage) private var lang
    @ViewState private var hovered = false

    var body: some View {
        HStack(spacing: Space.x12) {
            leading
            VStack(alignment: .leading, spacing: 0) {
                Text(row.title)
                    .font(TextStyle.name.font())
                    .frame(minHeight: TextStyle.body.lineHeight)
                if let detail = row.detail, !detail.isEmpty {
                    Group {
                        if row.isPath {
                            Text(detail).mono(size: TextStyle.detail.size - 0.5)
                                .textSelection(.enabled)
                        } else {
                            Text(detail).text(.detail)
                        }
                    }
                    .foregroundStyle(
                        row.failed ? theme.danger : row.off ? theme.tertiary : theme.secondary
                    )
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Spinner()
                .opacity(row.busy ? 1 : 0)
                .frame(width: row.busy ? nil : 0)
                .accessibilityHidden(!row.busy)
            if let play = row.play {
                SmallIconButton(icon: .play, label: lang.t("Play", "再生"), action: play)
            }
            if row.mayReset {
                Group {
                    if let reset = row.reset {
                        SmallIconButton(
                            icon: .reset, label: lang.t("Reset", "デフォルトに戻す"), action: reset)
                    } else {
                        Color.clear
                    }
                }
                .frame(width: Space.x24, height: Space.x24)
                .padding(.horizontal, -Space.x4)
            }
            if let hint = row.hint { KeyLabel(keys: hint, raised: here) }
            ForEach(Array(row.swatches.enumerated()), id: \.offset) { _, swatch in
                SwatchView(swatch: swatch)
            }
            control
        }
        .foregroundStyle(row.adds ? theme.accent : row.off ? theme.tertiary : theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
        .frame(minHeight: Size.settingsRow)
        .background {
            if here || hovered && row.acts {
                RoundedRectangle(cornerRadius: Radius.field)
                    .fill(here ? theme.pressed : theme.fill)
                    .padding(Space.x4)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if row.acts { act() } }
        .onHover { hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(row.title)
    }

    private var leading: some View {
        AgentMark(icon: row.icon)
            .foregroundStyle(
                row.adds ? theme.accent : row.off ? theme.tertiary : theme.secondary)
    }

    @ViewBuilder private var control: some View {
        Group {
            switch row.control {
            case .none, .tiles: EmptyView()
            case .value(let text): quiet(text)
            case .toggle(let on, let set):
                Switch(label: row.title, isOn: Binding(get: { on }, set: set), raised: here)
            case .choice(let value, let among, let set):
                Segments(
                    label: row.title, selection: value,
                    options: among.map { SelectOption(value: $0.value, title: $0.title) },
                    raised: here, choose: set)
            case .slider(let number, let set):
                RowSlider(label: row.title, number: number, here: here, set: set)
                quiet(number.shown).frame(minWidth: 36, alignment: .trailing).monospacedDigit()
            case .stepper(let number, let set):
                RowStepper(label: row.title, number: number, here: here, set: set)
            case .list(let shown, _) where row.adds:
                Button(action: act) { Icon(.chevronsUpDown, size: Size.smallIcon) }
                    .buttonStyle(.plain)
                    .foregroundStyle(theme.tertiary)
                    .accessibilityLabel(shown.isEmpty ? row.title : shown)
            case .list(let shown, _):
                Button(action: act) {
                    HStack(spacing: Space.x6) {
                        Text(shown).lineLimit(1).truncationMode(.middle)
                        Icon(.chevronsUpDown, size: Size.smallIcon)
                    }
                    .frame(maxWidth: 220, alignment: .trailing)
                    .fixedSize()
                }
                .buttonStyle(.pill(raised: here))
                .accessibilityLabel(row.title)
                .accessibilityValue(shown)
            case .button(let title, let danger, _):
                Button(title, action: act)
                    .buttonStyle(.pill(danger ? .ends : .normal, raised: here))
            case .both(let value, let title, _):
                quiet(value)
                Button(title, action: act).buttonStyle(.pill(raised: here))
            case .leads(let value, _):
                if let value { quiet(value) }
                Icon(.chevronRight, size: Size.smallIcon).foregroundStyle(theme.tertiary)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { act() }
            case .keys(let keys, _):
                KeyLabel(keys: keys, raised: here)
            case .code(let address): SmallCode(address: address)
            case .key(let shown, _):
                Button(action: act) {
                    Text(
                        awaiting
                            ? lang.t("Press a key…", "キーを押してください…")
                            : KeyText.words(shown, lang))
                }
                .buttonStyle(.pill(awaiting ? .awaits : .normal, raised: here))
                .accessibilityLabel(row.title)
                .accessibilityValue(shown)
            }
        }
        .disabled(row.off)
        .focusable(false)
    }

    private func quiet(_ text: String) -> some View {
        Text(text)
            .text(.body)
            .foregroundStyle(row.off ? theme.tertiary : theme.secondary)
            .lineLimit(1)
            .fixedSize()
    }
}

/// An icon that does something small beside a row's control.
private struct SmallIconButton: View {
    let icon: Glyph
    let label: String
    let action: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        Button(action: action) {
            Icon(icon, size: Size.smallIcon)
                .foregroundStyle(hovered ? theme.ink : theme.secondary)
                .frame(width: Space.x24, height: Space.x24)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 }
        .help(label)
        .accessibilityLabel(label)
    }
}

/// A slider with steps, 140 wide.
private struct RowSlider: View {
    let label: String
    let number: RowNumber
    let here: Bool
    let set: (Double) -> Void
    @Environment(\.theme) private var theme

    private static let width: CGFloat = 140
    private static let knob: CGFloat = 18

    var body: some View {
        let at = Self.width * share
        ZStack(alignment: .leading) {
            Capsule().fill(here ? theme.tertiary : theme.pressed).frame(height: 4)
            Capsule().fill(theme.accent).frame(width: at, height: 4)
            Circle()
                .fill(.white)
                .shadow(color: .black.opacity(0.35), radius: 1.5, y: 1)
                .frame(width: Self.knob, height: Self.knob)
                .offset(x: at - Self.knob / 2)
        }
        .frame(width: Self.width, height: Self.knob)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0).onChanged { drag in
                let part = min(1, max(0, drag.location.x / Self.width))
                let raw = number.least + part * (number.most - number.least)
                let next = RowNumber(
                    value: raw, least: number.least, most: number.most, step: number.step,
                    shown: ""
                ).moved(by: 0)
                if next != number.value { set(next) }
            }
        )
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue(number.shown)
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: set(number.moved(by: 1))
            case .decrement: set(number.moved(by: -1))
            @unknown default: break
            }
        }
    }

    private var share: CGFloat {
        guard number.most > number.least else { return 0 }
        return min(1, max(0, (number.value - number.least) / (number.most - number.least)))
    }
}

private struct RowStepper: View {
    let label: String
    let number: RowNumber
    let here: Bool
    let set: (Double) -> Void
    @Environment(\.theme) private var theme
    @Environment(\.appLanguage) private var lang

    var body: some View {
        HStack(spacing: 0) {
            step(.minus, lang.t("Less", "減らす"), by: -1)
            Text(number.shown)
                .font(TextStyle.body.font(.medium))
                .monospacedDigit()
                .frame(minWidth: Space.x24)
            step(.plus, lang.t("More", "増やす"), by: 1)
        }
        .frame(height: Size.tab)
        .background(
            here ? theme.raised : theme.fill, in: RoundedRectangle(cornerRadius: Radius.row)
        )
        .fixedSize()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
        .accessibilityValue(number.shown)
    }

    private func step(_ icon: Glyph, _ words: String, by steps: Double) -> some View {
        let next = number.moved(by: steps)
        return Button {
            set(next)
        } label: {
            Icon(icon, size: Size.smallIcon)
                .foregroundStyle(theme.secondary)
                .frame(width: Size.tab, height: Size.tab)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(next == number.value)
        .opacity(next == number.value ? Strength.dimmed : 1)
        .accessibilityLabel(words)
    }
}

/// The list a row opens, over the page.
private struct RowListView: View {
    let list: RowList
    let chosen: Int
    let room: CGFloat
    let onChoose: (Int) -> Void
    let onTake: (Int) -> Void
    @Environment(\.theme) private var theme

    private static let parting: CGFloat = 13

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(list.items.indices, id: \.self) { index in
                        let item = list.items[index]
                        if item.parted {
                            Line()
                                .padding(.horizontal, Space.x10)
                                .frame(height: Self.parting)
                        }
                        Button {
                            onTake(index)
                        } label: {
                            row(item, chosen: index == chosen)
                        }
                        .buttonStyle(.plain)
                        .focusable(false)
                        .onHover { if $0, list.preview == nil { onChoose(index) } }
                        .accessibilityAddTraits(item.value == list.chosen ? .isSelected : [])
                        .id(index)
                    }
                }
                .padding(Space.x6)
            }
            .scrollIndicators(.never)
            .onAppear { proxy.scrollTo(chosen) }
            .onChange(of: chosen) { proxy.scrollTo($1) }
        }
        .frame(width: width, height: Self.height(of: list, in: room))
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }

    private func row(_ item: RowList.Item, chosen: Bool) -> some View {
        HStack(spacing: Space.x8) {
            if let swatch = item.swatch { SwatchView(swatch: swatch) }
            if let icon = item.icon {
                AgentMark(icon: icon).foregroundStyle(theme.secondary)
            }
            Text(item.title)
                .text(.name)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !item.detail.isEmpty {
                Text(item.detail).text(.detail).foregroundStyle(theme.tertiary)
            }
            if let keys = item.keys {
                KeyLabel(keys: keys, raised: chosen)
            } else if item.value == list.chosen {
                Icon(.check, size: Size.smallIcon).foregroundStyle(theme.secondary)
            }
        }
        .rowFace(chosen: chosen)
    }

    private var width: CGFloat {
        if list.items.contains(where: { $0.swatch != nil }) { return 304 }
        let font = NSFont.systemFont(ofSize: TextStyle.name.size)
        let widest =
            list.items.map { item in
                (item.title as NSString).size(withAttributes: [.font: font]).width
                    + (item.icon == nil ? 0 : Size.icon + Space.x8)
                    + (item.keys == nil ? Size.smallIcon + Space.x8 : 56)
            }.max() ?? 0
        return min(360, max(160, ceil(widest) + 2 * (Space.x10 + Space.x6) + Space.x4))
    }

    private static func height(of list: RowList, in room: CGFloat) -> CGFloat {
        let partings = list.items.filter(\.parted).count
        let whole =
            CGFloat(list.items.count) * Size.row + CGFloat(partings) * parting + 2 * Space.x6
        return min(whole, max(3 * Size.row, room - 2 * Space.x8))
    }

    /// Beside its row, and all of it on the page.
    static func top(of list: RowList, beside row: CGRect, in room: CGFloat) -> CGFloat {
        let height = height(of: list, in: room)
        return min(max(Space.x8, row.midY - Size.row), max(Space.x8, room - height - Space.x8))
    }
}

/// A theme in small: its ground and five of its colours.
private struct SwatchView: View {
    let swatch: DeskSwatch
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x4) {
            ForEach(Array(swatch.hues.prefix(5).enumerated()), id: \.offset) { _, hue in
                Circle().fill(Color(rgb: hue)).frame(width: 6, height: 6)
            }
        }
        .frame(width: 64, height: Space.x20)
        .background(
            Color(rgb: swatch.background), in: RoundedRectangle(cornerRadius: Radius.small)
        )
        .overlay(
            RoundedRectangle(cornerRadius: Radius.small)
                .strokeBorder(theme.line, lineWidth: Size.line)
        )
        .accessibilityHidden(true)
    }
}

extension View {
    /// Tells where it lies in the space of that name.
    fileprivate func placed(
        in space: String, _ tell: @escaping (CGRect) -> Void
    ) -> some View {
        onGeometryChange(for: CGRect.self) {
            $0.frame(in: .named(space))
        } action: {
            tell($0)
        }
    }
}
