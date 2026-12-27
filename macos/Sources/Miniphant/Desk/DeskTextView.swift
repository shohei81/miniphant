import AppKit
import MphantFFI
import SwiftUI

/// The text of a window: a file, a folder, a diff, a shell's frozen terminal
/// or the help. Only the lines on show are asked for and drawn, however long
/// the text is. It takes no keys: the desk moves the cursor.
///
/// A line's gutter stands left of it in quiet text. A sign at the end of the
/// gutter of an added or removed line (`+`, `-`, `−`) is drawn in its colour.
/// The icon of a line stands before its text, and at the right edge what is
/// known of it: lines added and removed, a file's size. The heading of a
/// file's changes begins at the left edge, over the line numbers.
///
/// A line that is wider than the window goes on out of sight, or below, broken
/// between characters, where the text `wraps`.
struct DeskTextView: NSViewRepresentable {
    /// How many lines the text has.
    let count: Int
    let wraps: Bool
    /// The first line on show, as the desk wants it.
    let top: Int
    let cursor: DeskPosition?
    /// The window has the keyboard: the cursor is solid.
    let focused: Bool
    /// Changes whenever the lines may read otherwise than before.
    let revision: Int
    let lines: (Range<Int>) -> [DeskLine]
    /// A click on a character, or a drag to one (`extend`).
    let onClick: (_ line: Int, _ column: Int, _ extend: Bool) -> Void
    /// Two clicks on a line that stands for something: a file, a session.
    let onOpen: () -> Void
    /// The first line that is wholly on show and how many fit, after a change
    /// of size and after the wheel.
    let onView: (_ top: Int, _ rows: Int) -> Void
    /// What the text is, for VoiceOver.
    let label: String
    /// The font and measures of the terminal whose text this is; the app's
    /// own otherwise.
    var face: TerminalFace? = nil
    @Environment(\.theme) private var theme

    func makeNSView(context: Context) -> TextCanvas { TextCanvas() }

    func updateNSView(_ view: TextCanvas, context: Context) {
        view.lines = lines
        view.onClick = onClick
        view.onOpen = onOpen
        view.onView = onView
        view.setAccessibilityLabel(label)
        view.show(
            .init(
                count: count, wraps: wraps, top: top, cursor: cursor, focused: focused,
                revision: revision),
            theme: theme, face: face)
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: TextCanvas, context: Context
    ) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: .init(width: 400, height: 200))
    }
}

/// Draws the text of a `DeskTextView` with Core Text on a grid of cells.
final class TextCanvas: NSView {
    struct Content: Equatable {
        var count = 0
        var wraps = false
        var top = 0
        var cursor: DeskPosition?
        var focused = false
        var revision = -1
    }

    /// The theme's colours for Core Graphics. `background`
    /// is the letter under the cursor; the ground is the window's.
    private struct Colors {
        let background, ink, secondary, quiet, fill, line, selected, found, added,
            addedLine: CGColor
        let removed, removedLine, accent, magenta: CGColor
        let normal, insert, visual, program: CGColor

        init(_ theme: Theme) {
            background = NSColor(theme.background).cgColor
            ink = NSColor(theme.ink).cgColor
            secondary = NSColor(theme.secondary).cgColor
            quiet = NSColor(theme.tertiary).cgColor
            fill = NSColor(theme.fill).cgColor
            line = NSColor(theme.line).cgColor
            selected = NSColor(theme.accentSoft).cgColor
            found = NSColor(theme.pressed).cgColor
            added = NSColor(theme.added).cgColor
            addedLine = NSColor(theme.addedLine).cgColor
            removed = NSColor(theme.removed).cgColor
            removedLine = NSColor(theme.removedLine).cgColor
            accent = NSColor(theme.accent).cgColor
            magenta = NSColor(theme.magenta).cgColor
            normal = NSColor(theme.modeNormal.ground).cgColor
            insert = NSColor(theme.modeInsert.ground).cgColor
            visual = NSColor(theme.modeVisual.ground).cgColor
            program = NSColor(theme.modeProgram.ground).cgColor
        }

        func paint(_ paint: DeskPaint) -> CGColor {
            switch paint {
            case .heading: ink
            case .key: accent
            case .group: magenta
            case .command: quiet
            case .added: added
            case .removed: removed
            case .modeNormal: normal
            case .modeInsert: insert
            case .modeVisual: visual
            case .modeProgram: program
            }
        }
    }

    /// A line on show, with its characters placed.
    private struct Row {
        let line: DeskLine
        let text: LineGrid
        let gutter: LineGrid
        /// The cells its rows begin at, when it goes on below.
        var starts = [0]

        /// The row that a cell is in.
        func row(of cell: Int) -> Int {
            max(0, (starts.firstIndex { $0 > cell } ?? starts.count) - 1)
        }
    }

    var lines: (Range<Int>) -> [DeskLine] = { _ in [] }
    var onClick: (_ line: Int, _ column: Int, _ extend: Bool) -> Void = { _, _, _ in }
    var onOpen: () -> Void = {}
    var onView: (_ top: Int, _ rows: Int) -> Void = { _, _ in }

    private(set) var geometry = TextGeometry(cell: TextFace.regular.cell, inset: inset)
    /// Kept free around a text of the app's own.
    private static let inset = CGPoint(x: Space.x12, y: Space.x8)
    private var content = Content()
    private var theme: Theme?
    private var terminal: TerminalFace?
    private var colors = Colors(.light)
    private var regular = TextFace.regular
    private var heavy = TextFace(MonoFont(), .semibold)
    private var dots = LineGrid("…", face: .regular)
    /// The icons in their colour.
    private var icons: [String: NSImage] = [:]
    /// The lines of `geometry.visible`.
    private var rows: [Row] = []
    /// The grids of the lines last on show, for the next time they are.
    private var grids: [Grid: LineGrid] = [:]
    /// The top line and number of rows the desk was last told.
    private var told: (top: Int, rows: Int)?
    private var telling = false
    /// The cursor the text was last moved sideways for.
    private var followed: DeskPosition?
    /// Where the mouse went down or was dragged to last.
    private var dragged: (line: Int, column: Int)?
    private var dragging: Timer?
    private var thumbShown = false
    private var thumbHides: Task<Void, Never>?

    private struct Grid: Hashable {
        let text: String
        let heavy: Bool
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        clipsToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.textArea)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override var isFlipped: Bool { true }

    // MARK: - Content

    func show(_ next: Content, theme: Theme, face: TerminalFace? = nil) {
        let newFace = terminal != face || (face == nil && self.theme?.mono != theme.mono)
        if self.theme != theme || newFace {
            self.theme = theme
            colors = Colors(theme)
            icons = [:]
            needsDisplay = true
        }
        if newFace { wear(face, theme.mono) }
        guard next != content || newFace else { return }
        let earlier = content
        content = next
        var unmoved = earlier
        unmoved.revision = next.revision
        let read = unmoved == next && !newFace ? lines(geometry.visible) : nil
        // Most of what the desk does is in another window.
        if let read, read.elementsEqual(rows.lazy.map(\.line)) { return }
        if next.count != earlier.count {
            geometry.count = next.count
            geometry.gutter = 0
            geometry.position = min(geometry.position, Double(max(0, next.count - 1)))
            followed = nil
        }
        if next.wraps != earlier.wraps {
            geometry.position = geometry.position.rounded(.down)
            geometry.shift = 0
            geometry.tall = []
            followed = nil
        }
        // The desk's word counts, unless it only repeats what it was told: the
        // trackpad may stand between two lines.
        if next.top != earlier.top || earlier.revision < 0, next.top != told?.top {
            geometry.position = Double(next.top)
            told = (next.top, told?.rows ?? 0)
        }
        // Lines that got shorter leave room for more.
        load(next.wraps ? nil : read)
        follow()
        if let cursor = next.cursor, cursor != earlier.cursor {
            announce(cursor, from: earlier.cursor)
        }
        tell()
    }

    /// Takes a terminal's font and measures, or the app's own again.
    private func wear(_ face: TerminalFace?, _ mono: MonoFont) {
        terminal = face
        regular = face.map { TextFace($0) } ?? TextFace(mono)
        heavy = face == nil ? TextFace(mono, .semibold) : regular
        dots = LineGrid("…", face: regular)
        grids = [:]
        geometry.cell = regular.cell
        geometry.lineHeight = face?.cell.height ?? mono.lineHeight
        geometry.inset = face?.inset ?? Self.inset
        geometry.gutter = 0
        followed = nil
    }

    /// Moves the text sideways to a cursor that has moved.
    private func follow() {
        guard !content.wraps, let cursor = content.cursor, cursor != followed,
            geometry.size.width > 0, let row = row(Int(cursor.line))
        else { return }
        followed = cursor
        var own = geometry(of: row)
        own.reveal(row.text.cells(of: Int(cursor.column)), of: row.text.width)
        geometry.shift = own.shift
    }

    /// Asks for the lines on show, unless they were `read` just now.
    private func load(_ read: [DeskLine]? = nil) {
        // Each line takes a row at least.
        geometry.tall = []
        let visible = geometry.visible
        var widest = geometry.gutter
        if geometry.gutter == 0, content.count > visible.upperBound {
            // The last line's number is the widest: the text does not move
            // aside once it comes into view.
            widest =
                lines(content.count - 1..<content.count).first.map {
                    grid($0.gutter, heavy: false).width
                } ?? 0
        }
        let kept = grids
        grids = [:]
        rows = (read ?? lines(visible)).map { line in
            let text = grid(
                line.text,
                heavy: line.kind == .heading || line.spans.contains { $0.paint == .heading },
                kept: kept)
            let gutter = grid(line.gutter, heavy: false, kept: kept)
            widest = max(widest, gutter.width)
            return Row(line: line, text: text, gutter: gutter)
        }
        geometry.gutter = widest
        geometry.icons =
            rows.contains { $0.line.icon != nil && $0.line.kind != .heading } ? Self.iconRoom : 0
        if content.wraps {
            for index in rows.indices { rows[index].starts = starts(of: rows[index]) }
            geometry.tall = rows.map(\.starts.count)
            geometry.trim()
            rows.removeLast(rows.count - geometry.tall.count)
        }
        needsDisplay = true
    }

    private func starts(of row: Row) -> [Int] {
        row.text.starts(every: geometry(of: row).columns)
    }

    /// How many rows a line takes, on show or not.
    private func height(of line: Int) -> Int {
        if let known = row(line) { return known.starts.count }
        guard let read = lines(line..<line + 1).first else { return 1 }
        return starts(
            of: Row(
                line: read, text: grid(read.text, heavy: read.kind == .heading),
                gutter: grid(read.gutter, heavy: false))
        ).count
    }

    private static let iconRoom = Size.icon + Space.x8

    /// Where the text of a line stands: a heading at the left edge, and short
    /// of what is at the right edge.
    private func geometry(of row: Row) -> TextGeometry {
        var own = geometry
        if row.line.kind == .heading {
            own.gutter = 0
            own.icons = row.line.icon == nil ? 0 : Self.iconRoom
        }
        let trailing = trailing(of: row).reduce(0) { $0 + $1.text.width + 1 }
        if trailing > 0 { own.size.width -= CGFloat(trailing + 1) * own.cell }
        return own
    }

    /// What stands at the right edge of a line, from the left.
    private func trailing(of row: Row) -> [(text: LineGrid, color: CGColor)] {
        var parts: [(LineGrid, CGColor)] = []
        let (added, removed) = (row.line.added, row.line.removed)
        if let added, added > 0 {
            parts.append((grid("+\(added)", heavy: false), colors.added))
        }
        if let removed, removed > 0 {
            parts.append((grid("−\(removed)", heavy: false), colors.removed))
        }
        if !row.line.detail.isEmpty {
            parts.append((grid(row.line.detail, heavy: false), colors.quiet))
        }
        return parts
    }

    private func grid(_ text: String, heavy: Bool, kept: [Grid: LineGrid] = [:]) -> LineGrid {
        let key = Grid(text: text, heavy: heavy)
        if let known = grids[key] { return known }
        let made = kept[key] ?? LineGrid(text, face: heavy ? self.heavy : regular)
        grids[key] = made
        return made
    }

    private func row(_ line: Int) -> Row? {
        let index = line - geometry.visible.lowerBound
        return rows.indices.contains(index) ? rows[index] : nil
    }

    /// Tells the desk what is on show when that changed: after the current
    /// update, which must not change what it draws.
    private func tell() {
        guard geometry.size.height > 0, !telling,
            told?.top != geometry.top || told?.rows != geometry.rows
        else { return }
        telling = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            telling = false
            let now = (top: geometry.top, rows: geometry.rows)
            guard told?.top != now.top || told?.rows != now.rows else { return }
            told = now
            onView(now.top, now.rows)
        }
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        guard size != geometry.size else { return }
        geometry.size = size
        followed = nil
        load()
        follow()
        tell()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { endDrag() }
    }

    // MARK: - Drawing

    override func draw(_ dirty: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        // As libghostty draws letters.
        if terminal != nil { context.setShouldSmoothFonts(false) }
        // A line on its way out does not reach into the space above.
        context.clip(
            to: CGRect(
                x: 0, y: geometry.inset.y, width: bounds.width,
                height: max(0, bounds.height - geometry.inset.y)))
        for (index, row) in rows.enumerated() {
            let line = geometry.visible.lowerBound + index
            draw(row, line: line, in: context)
        }
        context.restoreGState()
        drawThumb(in: context)
    }

    private func draw(_ row: Row, line: Int, in context: CGContext) {
        let height = geometry.lineHeight * CGFloat(row.starts.count)
        let y = geometry.y(of: line)
        let whole = CGRect(x: 0, y: y, width: bounds.width, height: height)
        switch row.line.kind {
        case .added: fill(whole, colors.addedLine, in: context)
        case .removed: fill(whole, colors.removedLine, in: context)
        case .hunk: fill(whole, colors.fill, in: context)
        case .heading:
            for edge in [y, y + height - Size.line] where edge > 0 {
                fill(
                    CGRect(x: 0, y: edge, width: bounds.width, height: Size.line), colors.line,
                    in: context)
            }
        case .plain, .quiet:
            // In a list the line is what the cursor chooses.
            if row.line.icon != nil, content.cursor.map({ Int($0.line) == line }) == true {
                fill(whole, colors.fill, in: context)
            }
        }
        drawGutter(row, y: y, in: context)
        drawTrailing(row, y: y, in: context)

        var geometry = geometry(of: row)
        if let icon = row.line.icon { drawIcon(icon, x: geometry.left - Self.iconRoom, y: y) }
        guard content.wraps else { return draw(row, line: line, y: y, geometry, in: context) }
        for (index, start) in row.starts.enumerated() {
            geometry.shift = start
            draw(
                row, line: line, y: y + CGFloat(index) * geometry.lineHeight, geometry,
                upTo: index + 1 < row.starts.count ? row.starts[index + 1] : nil, in: context)
        }
    }

    /// The text of a line from the cell on that is at the left edge: as far as
    /// there is room, or up to the next of its rows.
    private func draw(
        _ row: Row, line: Int, y: CGFloat, _ geometry: TextGeometry, upTo end: Int? = nil,
        in context: CGContext
    ) {
        let height = geometry.lineHeight
        let shift = geometry.shift
        let area = CGRect(
            x: geometry.left, y: y,
            width: end.map { CGFloat($0 - shift) * geometry.cell }
                ?? max(0, geometry.size.width - geometry.left),
            height: height)
        context.saveGState()
        defer { context.restoreGState() }
        context.clip(to: area)
        if let selected = row.line.selected {
            let cells = row.text.cells(from: Int(selected.start), to: Int(selected.end))
            fill(frame(of: cells, y: y, in: geometry), colors.selected, in: context)
        }
        for found in row.line.found {
            let cells = row.text.cells(from: Int(found.start), to: Int(found.end))
            context.setFillColor(colors.found)
            context.addPath(
                CGPath(
                    roundedRect: frame(of: cells, y: y, in: geometry).insetBy(dx: 0, dy: 1),
                    cornerWidth: 3,
                    cornerHeight: 3, transform: nil))
            context.fillPath()
        }
        let ink =
            switch row.line.kind {
            case .hunk, .quiet: colors.quiet
            case .plain, .added, .removed, .heading: colors.ink
            }
        let shown = shift..<shift + geometry.columns + 2
        // Where the line goes on, dots stand in place of its edge cells.
        let cut = (
            left: !content.wraps && shift > 0 && row.text.width > 0,
            right: !content.wraps && row.text.width > shift + geometry.columns
        )
        let last = shift + geometry.columns - 1
        context.saveGState()
        if cut.left || cut.right {
            let from = geometry.x(of: cut.left ? shift + 1 : shift)
            let to = cut.right ? geometry.x(of: last) : geometry.size.width
            context.clip(to: CGRect(x: from, y: y, width: max(0, to - from), height: height))
        }
        for (cells, color) in painted(row, in: ink) {
            context.saveGState()
            if let cells { context.clip(to: frame(of: cells, y: y, in: geometry)) }
            drawText(row.text, cells: shown, x: geometry.x(of: 0), y: y, color: color, in: context)
            context.restoreGState()
        }
        context.restoreGState()
        for (dotted, cell) in [(cut.left, shift), (cut.right, last)] where dotted {
            drawText(
                dots, cells: 0..<1, x: geometry.x(of: cell), y: y, color: colors.quiet, in: context)
        }
        if let cursor = content.cursor, Int(cursor.line) == line {
            let box = frame(of: row.text.cells(of: Int(cursor.column)), y: y, in: geometry)
            if content.focused {
                fill(box, colors.ink, in: context)
                context.clip(to: box)
                drawText(
                    row.text, cells: shown, x: geometry.x(of: 0), y: y, color: colors.background,
                    in: context)
            } else {
                context.setStrokeColor(colors.ink)
                context.setLineWidth(1)
                context.stroke(box.insetBy(dx: 0.5, dy: 0.5))
            }
        }
    }

    /// The pieces of a line with the colour each has; no cells for all of it.
    private func painted(_ row: Row, in ink: CGColor) -> [(cells: Range<Int>?, color: CGColor)] {
        guard !row.line.spans.isEmpty else { return [(nil, ink)] }
        var pieces: [(cells: Range<Int>?, color: CGColor)] = []
        var column = 0
        func add(to end: Int, _ color: CGColor) {
            guard end > column else { return }
            pieces.append((row.text.cells(from: column, to: end), color))
            column = end
        }
        for span in row.line.spans {
            add(to: Int(span.start), ink)
            add(to: Int(span.end), colors.paint(span.paint))
        }
        add(to: row.text.count, ink)
        return pieces
    }

    private func drawTrailing(_ row: Row, y: CGFloat, in context: CGContext) {
        var edge = bounds.width - geometry.inset.x
        for part in trailing(of: row).reversed() {
            edge -= CGFloat(part.text.width) * geometry.cell
            drawText(
                part.text, cells: 0..<part.text.width, x: edge, y: y, color: part.color,
                in: context)
            edge -= geometry.cell
        }
    }

    private func drawIcon(_ name: String, x: CGFloat, y: CGFloat) {
        guard let icon = icons[name] ?? tinted(name) else { return }
        icons[name] = icon
        icon.draw(
            in: CGRect(
                x: x, y: y + (geometry.lineHeight - Size.icon) / 2, width: Size.icon,
                height: Size.icon),
            from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }

    private func tinted(_ name: String) -> NSImage? {
        guard let icon = Icons.image(name, size: Size.icon),
            let color = NSColor(cgColor: colors.secondary)
        else { return nil }
        return NSImage(size: icon.size, flipped: false) { all in
            icon.draw(in: all)
            color.setFill()
            all.fill(using: .sourceAtop)
            return true
        }
    }

    /// The gutter ends at the same place in every line.
    private func drawGutter(_ row: Row, y: CGFloat, in context: CGContext) {
        guard let last = row.gutter.text.last else { return }
        let x =
            geometry.inset.x
            + CGFloat(geometry.gutter - row.gutter.width) * geometry.cell
        let sign: CGColor? =
            switch row.line.kind {
            case .added: colors.added
            case .removed: colors.removed
            case .plain, .hunk, .heading, .quiet: nil
            }
        let all = 0..<row.gutter.width
        guard let sign, "+-−".contains(last) else {
            drawText(row.gutter, cells: all, x: x, y: y, color: colors.quiet, in: context)
            return
        }
        let edge = x + CGFloat(row.gutter.width - 1) * geometry.cell
        for (color, from, to) in [(colors.quiet, x, edge), (sign, edge, edge + geometry.cell)] {
            context.saveGState()
            context.clip(to: CGRect(x: from, y: y, width: to - from, height: geometry.lineHeight))
            drawText(row.gutter, cells: all, x: x, y: y, color: color, in: context)
            context.restoreGState()
        }
    }

    private func drawText(
        _ text: LineGrid, cells: Range<Int>, x: CGFloat, y: CGFloat, color: CGColor,
        in context: CGContext
    ) {
        context.saveGState()
        context.textMatrix = .identity
        context.setFillColor(color)
        // Letters stand upright in a view whose y grows downwards.
        context.translateBy(x: x, y: y + regular.baseline)
        context.scaleBy(x: 1, y: -1)
        for run in text.glyphs(in: cells) {
            CTFontDrawGlyphs(run.font, run.glyphs, run.positions, run.glyphs.count, context)
        }
        context.restoreGState()
    }

    private func frame(of cells: Range<Int>, y: CGFloat, in geometry: TextGeometry) -> CGRect {
        CGRect(
            x: geometry.x(of: cells.lowerBound), y: y,
            width: CGFloat(cells.count) * geometry.cell, height: geometry.lineHeight)
    }

    private func fill(_ rect: CGRect, _ color: CGColor, in context: CGContext) {
        context.setFillColor(color)
        context.fill(rect)
    }

    // MARK: - The mouse

    override func scrollWheel(with event: NSEvent) {
        let precise = event.hasPreciseScrollingDeltas
        let sideways = abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY)
        if sideways {
            slide(by: -event.scrollingDeltaX / (precise ? geometry.cell : 0.25))
            return
        }
        let earlier = geometry
        let rows = -event.scrollingDeltaY / (precise ? geometry.lineHeight : 1.0 / 3)
        if content.wraps {
            geometry.scroll(by: rows, height: height(of:))
        } else {
            geometry.scroll(by: rows)
        }
        guard geometry != earlier else { return }
        load()
        showThumb()
        tell()
    }

    /// Less than a cell of sideways movement, until it adds up to one.
    private var slid = 0.0

    private func slide(by cells: Double) {
        if content.wraps { return }
        slid += cells
        let whole = Int(slid)
        guard whole != 0 else { return }
        slid -= Double(whole)
        let widest = rows.map(\.text.width).max() ?? 0
        let furthest = max(geometry.shift, widest + TextGeometry.margin - geometry.columns)
        let shift = max(0, min(furthest, geometry.shift + whole))
        // A text that fits stays where it is.
        guard shift != geometry.shift, geometry.shift > 0 || widest > geometry.columns else {
            return
        }
        geometry.shift = shift
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        guard let place = place(of: event) else { return }
        dragged = place
        switch event.clickCount {
        case 2:
            guard let row = row(place.line) else { return }
            if row.line.icon != nil {
                onClick(place.line, place.column, false)
                return onOpen()
            }
            let text = row.text.text
            let word = Self.word(in: text, at: place.column)
            onClick(place.line, word.lowerBound, false)
            if word.count > 1 { onClick(place.line, word.upperBound - 1, true) }
        case 3:
            let count = row(place.line)?.text.count ?? 0
            onClick(place.line, 0, false)
            if count > 1 { onClick(place.line, count - 1, true) }
        default:
            onClick(place.line, place.column, event.modifierFlags.contains(.shift))
        }
    }

    override func mouseDragged(with event: NSEvent) {
        drag(to: event)
        // Held past an edge, the text keeps moving.
        let y = convert(event.locationInWindow, from: nil).y
        if y >= 0, y <= bounds.height {
            endDrag()
        } else if dragging == nil {
            dragging = .scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self, let window = self.window else { return }
                    let mouse = self.convert(window.mouseLocationOutsideOfEventStream, from: nil)
                    self.drag(to: mouse)
                }
            }
        }
    }

    override func mouseUp(with event: NSEvent) {
        endDrag()
        dragged = nil
    }

    private func endDrag() {
        dragging?.invalidate()
        dragging = nil
    }

    private func drag(to event: NSEvent) {
        drag(to: convert(event.locationInWindow, from: nil))
    }

    private func drag(to point: CGPoint) {
        guard let from = dragged, let place = place(at: point),
            place.line != from.line || place.column != from.column
        else { return }
        dragged = place
        onClick(place.line, place.column, true)
    }

    private func place(of event: NSEvent) -> (line: Int, column: Int)? {
        place(at: convert(event.locationInWindow, from: nil))
    }

    /// The character at a point; the last one of the line right of it.
    func place(at point: CGPoint) -> (line: Int, column: Int)? {
        guard content.count > 0 else { return nil }
        let line = geometry.line(at: point.y)
        let row = row(line)
        let text =
            row?.text ?? lines(line..<line + 1).first.map { grid($0.text, heavy: false) }
        guard let text else { return nil }
        var own = row.map(geometry(of:)) ?? geometry
        if content.wraps, let starts = row?.starts {
            let below = Int((point.y - geometry.y(of: line)) / geometry.lineHeight)
            own.shift = starts[min(max(0, below), starts.count - 1)]
        }
        let column = text.column(at: min(own.cell(at: point.x), own.shift + own.columns - 1))
        return (line, min(column, max(0, text.count - 1)))
    }

    /// The word, the run of blanks or the run of signs around a character.
    static func word(in text: String, at column: Int) -> Range<Int> {
        let characters = Array(text)
        guard characters.indices.contains(column) else { return column..<column }
        func kind(_ character: Character) -> Int {
            if character.isWhitespace { return 0 }
            return character.isLetter || character.isNumber || character == "_" ? 1 : 2
        }
        let wanted = kind(characters[column])
        var from = column
        var to = column + 1
        while from > 0, kind(characters[from - 1]) == wanted { from -= 1 }
        while to < characters.count, kind(characters[to]) == wanted { to += 1 }
        return from..<to
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .iBeam)
    }

    // MARK: - Where in the text this is

    /// A thin thumb at the right edge while the wheel turns. The status line
    /// says the place at other times.
    private func drawThumb(in context: CGContext) {
        guard thumbShown, content.count > geometry.rows else { return }
        let height = bounds.height - Space.x4
        let long = max(Space.x24, height * Double(geometry.rows) / Double(content.count))
        let along = min(1, geometry.position / Double(content.count - geometry.rows))
        let thumb = CGRect(
            x: bounds.width - Space.x6, y: Space.x2 + (height - long) * along, width: Space.x4,
            height: long)
        context.setFillColor(colors.quiet)
        context.addPath(
            CGPath(
                roundedRect: thumb, cornerWidth: Space.x2, cornerHeight: Space.x2, transform: nil))
        context.fillPath()
    }

    private func showThumb() {
        thumbShown = true
        thumbHides?.cancel()
        thumbHides = Task { [weak self] in
            try? await Task.sleep(for: .seconds(0.8))
            guard !Task.isCancelled, let self else { return }
            thumbShown = false
            needsDisplay = true
        }
    }
}

// MARK: - Accessibility

/// To VoiceOver the text is what is on show: asking for more would mean
/// reading tens of thousands of lines out of the desk.
extension TextCanvas {
    private var shownText: String {
        rows.map(\.text.text).joined(separator: "\n")
    }

    /// Where each line on show begins in `shownText`, in UTF-16 units.
    private var starts: [Int] {
        var at = 0
        return rows.map { row in
            defer { at += row.text.text.utf16.count + 1 }
            return at
        }
    }

    private func units(_ row: Row, upTo column: Int) -> Int {
        String(row.text.text.prefix(column)).utf16.count
    }

    /// The line and column at a UTF-16 offset of `shownText`.
    private func place(ofUnit unit: Int) -> (row: Int, column: Int) {
        let starts = starts
        let index = max(0, (starts.firstIndex { $0 > unit } ?? starts.count) - 1)
        guard rows.indices.contains(index) else { return (0, 0) }
        let text = rows[index].text.text
        let offset = min(max(0, unit - starts[index]), text.utf16.count)
        let end = String.Index(utf16Offset: offset, in: text)
        return (index, text[..<end].count)
    }

    private func announce(_ cursor: DeskPosition, from earlier: DeskPosition?) {
        guard content.focused else { return }
        NSAccessibility.post(element: self, notification: .selectedTextChanged)
        guard cursor.line != earlier?.line, NSWorkspace.shared.isVoiceOverEnabled, let window,
            let row = row(Int(cursor.line))
        else { return }
        // The view never has the keyboard itself, so the line is spoken.
        NSAccessibility.post(
            element: window, notification: .announcementRequested,
            userInfo: [
                .announcement: [
                    row.line.text, row.line.added.map { "+\($0)" },
                    row.line.removed.map { "−\($0)" }, row.line.detail,
                ].compactMap { $0 }.joined(separator: " "),
                .priority: NSAccessibilityPriorityLevel.high.rawValue,
            ])
    }

    override func accessibilityValue() -> Any? { shownText }

    override func accessibilityNumberOfCharacters() -> Int { shownText.utf16.count }

    override func accessibilityVisibleCharacterRange() -> NSRange {
        NSRange(location: 0, length: shownText.utf16.count)
    }

    override func accessibilitySelectedTextRange() -> NSRange {
        let starts = starts
        var range: NSRange?
        for (index, row) in rows.enumerated() {
            guard let selected = row.line.selected else { continue }
            let from = starts[index] + units(row, upTo: Int(selected.start))
            let to = starts[index] + units(row, upTo: Int(selected.end))
            let part = NSRange(location: from, length: to - from)
            range = range.map { NSUnionRange($0, part) } ?? part
        }
        if let range { return range }
        guard let cursor = content.cursor, let row = row(Int(cursor.line)) else {
            return NSRange(location: 0, length: 0)
        }
        let index = Int(cursor.line) - geometry.visible.lowerBound
        return NSRange(
            location: starts[index] + units(row, upTo: Int(cursor.column)), length: 0)
    }

    override func accessibilitySelectedText() -> String? {
        accessibilityString(for: accessibilitySelectedTextRange())
    }

    override func accessibilityInsertionPointLineNumber() -> Int {
        content.cursor.map { max(0, Int($0.line) - geometry.visible.lowerBound) } ?? 0
    }

    override func accessibilityLine(for index: Int) -> Int { place(ofUnit: index).row }

    override func accessibilityRange(forLine line: Int) -> NSRange {
        guard rows.indices.contains(line) else { return NSRange(location: NSNotFound, length: 0) }
        return NSRange(location: starts[line], length: rows[line].text.text.utf16.count)
    }

    override func accessibilityString(for range: NSRange) -> String? {
        let text = shownText as NSString
        guard range.location != NSNotFound, NSMaxRange(range) <= text.length else { return nil }
        return text.substring(with: range)
    }

    override func accessibilityRange(for point: NSPoint) -> NSRange {
        guard let window else { return NSRange(location: 0, length: 0) }
        let local = convert(window.convertPoint(fromScreen: point), from: nil)
        guard let place = place(at: local), let row = row(place.line) else {
            return NSRange(location: 0, length: 0)
        }
        let start = starts[place.line - geometry.visible.lowerBound]
        let from = units(row, upTo: place.column)
        return NSRange(
            location: start + from, length: units(row, upTo: place.column + 1) - from)
    }

    override func accessibilityFrame(for range: NSRange) -> NSRect {
        guard let window, !rows.isEmpty else { return .zero }
        let from = place(ofUnit: range.location)
        let to = place(ofUnit: NSMaxRange(range))
        let first = geometry.visible.lowerBound
        /// Of the cells of a line, in the row they begin in.
        func box(of cells: Range<Int>, at index: Int) -> CGRect {
            var own = geometry(of: rows[index])
            let below = rows[index].row(of: cells.lowerBound)
            if content.wraps { own.shift = rows[index].starts[below] }
            return self.frame(
                of: cells,
                y: geometry.y(of: first + index) + CGFloat(below) * geometry.lineHeight, in: own)
        }
        var frame = box(
            of: rows[from.row].text.cells(
                from: from.column, to: from.row == to.row ? to.column : .max), at: from.row)
        if to.row > from.row {
            frame = frame.union(
                box(of: rows[to.row].text.cells(from: 0, to: to.column), at: to.row))
        }
        return window.convertToScreen(convert(frame, to: nil))
    }
}
