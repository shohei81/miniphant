import CoreText
import MphantFFI
import SwiftUI
import UIKit

/// A live terminal: all of it with what scrolled away, or only some rows of
/// its screen.
struct TerminalView: UIViewRepresentable {
    let live: LiveTerminal
    /// Counted from the top of the screen; `nil` shows all of it.
    var rows: ClosedRange<Int>?
    @Binding var fontSize: CGFloat
    /// The keyboard is wanted; follows the user when they put it away.
    @Binding var typing: Bool
    /// The user did something to the terminal here.
    var touched: () -> Void = {}
    @Environment(\.ground) private var ground
    @Environment(\.pageLinks) private var links
    @Environment(\.openURL) private var openURL

    /// The text sizes a pinch reaches.
    static let sizes: ClosedRange<CGFloat> = 6...22
    static let defaultSize: CGFloat = 12

    func makeUIView(context: Context) -> TerminalScroll {
        TerminalScroll(live: live)
    }

    func updateUIView(_ view: TerminalScroll, context: Context) {
        // Read here so that a change of the terminal comes back to draw it.
        _ = live.version
        view.onFontSize = { fontSize = $0 }
        view.onTyping = { if typing != $0 { typing = $0 } }
        view.onTouch = touched
        // A dialog of the agent is over whatever a page would come beside.
        view.named = rows == nil ? links.map { links in { links.named(in: $0, code: false) } } : nil
        view.onLink = { openURL($0) }
        view.show(area: rows, fontSize: fontSize, ground: ground)
        view.setTyping(typing)
    }
}

/// The rows of a terminal that are in sight, drawn into the grid of its
/// cells. The scroll view moves; the canvas in it stays where the user looks.
final class TerminalScroll: UIScrollView, UIScrollViewDelegate,
    @preconcurrency UIEditMenuInteractionDelegate
{
    private let live: LiveTerminal
    private let canvas = TerminalCanvas()
    private let input = TerminalInput()
    private lazy var menu = UIEditMenuInteraction(delegate: self)
    private var area: ClosedRange<Int>?
    private var grid = TerminalGrid(cell: CGSize(width: 1, height: 1))
    private var fontSize: CGFloat = 0
    private var ground: Ground?
    /// How often the end was asked for, as far as this went there.
    private var returns = 0
    /// Whether the end is kept in sight as the program goes on.
    private var follows = true
    /// Whether it is still to go to where the user was, in the column before.
    private var comesBack = false
    /// What a drag asked of a program without history, short of a whole line.
    private var dragged: CGFloat = 0

    var onFontSize: ((CGFloat) -> Void)?
    var onTyping: ((Bool) -> Void)?
    var onTouch: (() -> Void)?
    /// Finds the pages of the session's machine that a text names.
    var named: ((String) -> [(range: Range<Int>, link: URL)])?
    var onLink: ((URL) -> Void)?

    init(live: LiveTerminal) {
        self.live = live
        follows = !live.isAway
        comesBack = live.isAway
        super.init(frame: .zero)
        delegate = self
        input.typing = self
        contentInsetAdjustmentBehavior = .never
        keyboardDismissMode = .interactive
        alwaysBounceVertical = false
        canvas.isUserInteractionEnabled = false
        addSubview(canvas)
        addSubview(input)
        addInteraction(menu)
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
        addGestureRecognizer(
            UILongPressGestureRecognizer(target: self, action: #selector(pressedLong)))
        let drag = UIPanGestureRecognizer(target: self, action: #selector(draggedProgram))
        drag.delegate = self
        addGestureRecognizer(drag)
        // The program's drag decides at once whether it is one.
        panGestureRecognizer.require(toFail: drag)
        isAccessibilityElement = true
        accessibilityTraits = .updatesFrequently
        accessibilityLabel = String(localized: "Terminal")
    }

    /// What is in sight, for whoever hears it: the canvas is a picture.
    override var accessibilityValue: String? {
        get { canvas.text }
        set {}
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func show(area: ClosedRange<Int>?, fontSize: CGFloat, ground: Ground) {
        if self.fontSize != fontSize {
            self.fontSize = fontSize
            canvas.font = TerminalFont(size: fontSize)
            grid.cell = canvas.font.cell
            input.font = canvas.font.regular
        }
        self.area = area
        if self.ground != ground {
            self.ground = ground
            let colors = ground.terminal
            canvas.palette = (uiColor(colors.background), uiColor(colors.foreground))
        }
        if returns != live.returns {
            returns = live.returns
            follows = true
        }
        backgroundColor = canvas.palette.background
        input.textColor = canvas.palette.foreground
        input.takesCommands = live.state?.typing == .normal
        refresh()
    }

    func setTyping(_ wanted: Bool) {
        guard wanted != input.isFirstResponder else { return }
        // Not while SwiftUI updates: the keyboard changes the layout.
        DispatchQueue.main.async { [input] in
            _ = wanted ? input.becomeFirstResponder() : input.resignFirstResponder()
        }
    }

    // MARK: - Layout

    /// The lines shown, counted from the oldest one there is.
    private var lines: Range<Int> {
        guard let screen = live.screen, let state = live.state else { return 0..<0 }
        let total = Int(screen.total())
        guard let area else { return 0..<total }
        let top = max(total - Int(state.rows), 0)
        let from = min(top + area.lowerBound, total)
        return from..<max(from, min(top + area.upperBound + 1, total))
    }

    /// Lays out what the terminal shows now and draws it.
    private func refresh() {
        let lines = lines
        let size = grid.content(cols: Int(live.state?.cols ?? 0), lines: lines.count)
        if contentSize != size { contentSize = size }
        if follows, !isTracking, !isDecelerating {
            let y = grid.following(
                cursor: cursor(in: lines)?.row, content: size.height, height: bounds.height)
            if contentOffset.y != y { contentOffset.y = y }
        } else if comesBack, bounds.height > 0, !lines.isEmpty {
            comesBack = false
            contentOffset.y = max(
                size.height - bounds.height - live.below * grid.cell.height, 0)
        }
        placeCanvas()
        canvas.setNeedsDisplay()
    }

    private func cursor(in lines: Range<Int>) -> TerminalCanvas.Cursor? {
        guard let cursor = live.screen?.cursor() else { return nil }
        let row = Int(cursor.row)
        guard lines.contains(row) else { return nil }
        return TerminalCanvas.Cursor(
            row: row - lines.lowerBound, col: Int(cursor.col), shape: cursor.shape)
    }

    private func placeCanvas() {
        let lines = lines
        canvas.frame = bounds
        let shown = grid.lines(in: bounds, of: lines.count)
        canvas.origin = CGPoint(
            x: TerminalGrid.margin - bounds.minX, y: grid.top(of: shown.lowerBound) - bounds.minY)
        canvas.rows =
            shown.isEmpty
            ? []
            : live.screen?.rows(
                first: UInt32(lines.lowerBound + shown.lowerBound), count: UInt32(shown.count))
                ?? []
        canvas.links =
            named.map {
                TerminalLink.all(in: canvas.rows, cols: Int(live.state?.cols ?? 0), named: $0)
            } ?? []
        let place = cursor(in: lines)
        canvas.cursor = place.flatMap { place in
            // Not by what is `shown`: the screen may have shrunk before its
            // rows were read.
            let row = place.row - shown.lowerBound
            return canvas.rows.indices.contains(row)
                ? TerminalCanvas.Cursor(row: row, col: place.col, shape: place.shape) : nil
        }
        if let place {
            input.frame = CGRect(
                x: TerminalGrid.margin + CGFloat(place.col) * grid.cell.width,
                y: grid.top(of: place.row), width: max(bounds.width, 100), height: grid.cell.height)
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if canvas.frame.size != bounds.size {
            refresh()
        } else if canvas.frame.origin != bounds.origin {
            placeCanvas()
            canvas.setNeedsDisplay()
        }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        guard isTracking || isDecelerating else { return }
        // Within a line of the end is the end.
        follows = contentOffset.y >= contentSize.height - bounds.height - grid.cell.height
        guard area == nil else { return }
        if live.isAway == follows { live.isAway = !follows }
        live.below = (contentSize.height - bounds.height - contentOffset.y) / grid.cell.height
    }

    // MARK: - Touch

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        onTouch?()
        if let link = canvas.link(at: tap.location(in: canvas)) {
            onLink?(link)
        } else {
            onTyping?(true)
        }
    }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        guard pinch.state == .changed else { return }
        // Whole points: a size between them blurs nothing but changes the grid.
        let size = (fontSize * pinch.scale).rounded()
        guard size != fontSize else { return }
        pinch.scale = 1
        onFontSize?(min(max(size, TerminalView.sizes.lowerBound), TerminalView.sizes.upperBound))
    }

    @objc private func pressedLong(_ press: UILongPressGestureRecognizer) {
        guard press.state == .began else { return }
        menu.presentEditMenu(
            with: UIEditMenuConfiguration(identifier: nil, sourcePoint: press.location(in: self)))
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
        suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        let copy = UIAction(
            title: String(localized: "Copy"), image: UIImage(named: Symbol.copy.rawValue)
        ) {
            [weak self] _ in
            UIPasteboard.general.string = self?.canvas.text
        }
        let paste = UIAction(
            title: String(localized: "Paste"), image: UIImage(named: Symbol.clipboardPaste.rawValue)
        ) { [weak self] _ in
            if let text = UIPasteboard.general.string { self?.paste(text) }
        }
        return UIMenu(children: [copy, paste])
    }

    /// A full-screen program keeps its history itself: a drag goes to it.
    @objc private func draggedProgram(_ drag: UIPanGestureRecognizer) {
        if drag.state == .began { dragged = 0 }
        dragged += drag.translation(in: self).y
        drag.setTranslation(.zero, in: self)
        let lines = Int(dragged / grid.cell.height)
        guard lines != 0 else { return }
        dragged -= CGFloat(lines) * grid.cell.height
        // The finger pulls the text: down brings back what is above.
        live.scroll(-lines)
    }

    override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard let pan = gesture as? UIPanGestureRecognizer, pan !== panGestureRecognizer else {
            return super.gestureRecognizerShouldBegin(gesture)
        }
        let way = pan.velocity(in: self)
        guard area == nil, live.screen?.alternate() == true, abs(way.y) > abs(way.x) else {
            return false
        }
        // What the keyboard covers is reached first, by scrolling here.
        return way.y > 0
            ? contentOffset.y <= 1 : contentOffset.y >= contentSize.height - bounds.height - 1
    }
}

extension TerminalScroll: UIGestureRecognizerDelegate {}

extension TerminalScroll: TerminalTyping {
    func type(_ text: String) {
        typed()
        live.type(text)
    }

    func press(_ key: String, ctrl: Bool, alt: Bool, shift: Bool) {
        typed()
        live.press(key, ctrl: ctrl, alt: alt, shift: shift)
    }

    func paste(_ text: String) {
        typed()
        live.paste(text)
    }

    func typingChanged() {
        onTyping?(input.isFirstResponder)
    }

    /// Whoever types wants to see what comes of it.
    private func typed() {
        follows = true
        if live.isAway { live.isAway = false }
        onTouch?()
    }
}

/// The monospaced font of a terminal in its styles, and the cell it makes.
struct TerminalFont {
    let regular: UIFont
    let bold: UIFont
    let italic: UIFont
    let boldItalic: UIFont
    let cell: CGSize
    let ascent: CGFloat

    init(size: CGFloat) {
        func font(_ weight: UIFont.Weight, _ italic: Bool) -> UIFont {
            let font = UIFont.monospacedSystemFont(ofSize: size, weight: weight)
            guard italic,
                let slanted = font.fontDescriptor.withSymbolicTraits(
                    font.fontDescriptor.symbolicTraits.union(.traitItalic))
            else { return font }
            return UIFont(descriptor: slanted, size: size)
        }
        regular = font(.regular, false)
        bold = font(.semibold, false)
        italic = font(.regular, true)
        boldItalic = font(.semibold, true)
        let width = ("0" as NSString).size(withAttributes: [.font: regular]).width
        // No space between the lines, or the boxes programs draw fall apart.
        cell = CGSize(width: width, height: regular.lineHeight.rounded(.up))
        ascent = regular.ascender + (cell.height - regular.lineHeight) / 2
    }

    func font(bold isBold: Bool, italic isItalic: Bool) -> UIFont {
        isBold ? (isItalic ? boldItalic : bold) : isItalic ? italic : regular
    }
}

/// Draws rows of a terminal with CoreText. Every character is put into its
/// own cells, so that a font with other widths, as for Japanese, cannot push
/// the rest of the line.
final class TerminalCanvas: UIView {
    struct Cursor {
        var row: Int
        var col: Int
        var shape: CursorShape
    }

    var rows: [ScreenLine] = []
    var cursor: Cursor?
    /// In `rows`.
    var links: [TerminalLink] = []
    var origin = CGPoint.zero
    var font = TerminalFont(size: TerminalView.defaultSize) {
        didSet { lines = [:] }
    }
    var palette = (background: UIColor.black, foreground: UIColor.white)
    var typeset: (NSAttributedString) -> CTLine = CTLineCreateWithAttributedString

    private struct Written: Hashable {
        let text: String
        let bold: Bool
        let italic: Bool
    }

    /// What was drawn before: most of a screen is the same in the next frame.
    private var lines: [Written: CTLine] = [:]
    /// Several times what a full screen of many colours takes.
    private static let mostLines = 4096

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        contentMode = .redraw
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// What is in sight, as text.
    var text: String { plainText(rows) }

    /// Where the cells of a link are.
    private func frame(of link: TerminalLink) -> CGRect {
        CGRect(
            x: origin.x + CGFloat(link.cols.lowerBound) * font.cell.width,
            y: origin.y + CGFloat(link.row) * font.cell.height,
            width: CGFloat(link.cols.count) * font.cell.width, height: font.cell.height)
    }

    /// The link a finger means: its rows are lower than that is.
    func link(at point: CGPoint) -> URL? {
        let near = links.map { ($0.link, frame(of: $0)) }
            .filter { $0.1.insetBy(dx: -12, dy: -12).contains(point) }
        return near.min { abs($0.1.midY - point.y) < abs($1.1.midY - point.y) }?.0
    }

    override func draw(_ rect: CGRect) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        palette.background.setFill()
        context.fill(bounds)
        let cell = font.cell
        for (index, row) in rows.enumerated() {
            let y = origin.y + CGFloat(index) * cell.height
            var col = 0
            for run in row.runs {
                let cells = Int(run.cells)
                let x = origin.x + CGFloat(col) * cell.width
                let frame = CGRect(
                    x: x, y: y, width: CGFloat(cells) * cell.width, height: cell.height)
                if frame.maxX > 0, frame.minX < bounds.width { draw(run, in: frame, context) }
                col += cells
            }
        }
        palette.foreground.setFill()
        for link in links {
            let frame = frame(of: link)
            context.fill(
                CGRect(
                    x: frame.minX, y: frame.minY + font.ascent + 1.5, width: frame.width, height: 1)
            )
        }
        if let cursor { draw(cursor, context) }
    }

    private func draw(_ run: ScreenRun, in frame: CGRect, _ context: CGContext) {
        var (fg, bg) = (
            run.fg.map(uiColor) ?? palette.foreground,
            run.bg.map(uiColor)
        )
        if run.inverse { (fg, bg) = (palette.background, palette.foreground) }
        if run.dim { fg = fg.withAlphaComponent(0.6) }
        if let bg {
            bg.setFill()
            // To whole pixels, or neighbours show a seam between them.
            let scale = traitCollection.displayScale
            let left = (frame.minX * scale).rounded() / scale
            let right = (frame.maxX * scale).rounded() / scale
            context.fill(
                CGRect(x: left, y: frame.minY, width: right - left, height: frame.height))
        }
        if !run.text.allSatisfy({ $0 == " " }) {
            draw(run, color: fg, at: frame.origin, context)
        }
        fg.setFill()
        if run.underline {
            context.fill(
                CGRect(
                    x: frame.minX, y: frame.minY + font.ascent + 1.5, width: frame.width, height: 1)
            )
        }
        if run.strike {
            context.fill(CGRect(x: frame.minX, y: frame.midY, width: frame.width, height: 1))
        }
    }

    /// `text` in the font of `run`, in whatever colour the context has.
    private func line(_ text: String, of run: ScreenRun) -> CTLine {
        let written = Written(text: text, bold: run.bold, italic: run.italic)
        if let line = lines[written] { return line }
        let line = typeset(
            NSAttributedString(
                string: text,
                attributes: [
                    .font: font.font(bold: run.bold, italic: run.italic),
                    NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String):
                        true,
                    // No ligatures: `->` is two cells.
                    .ligature: 0,
                ]))
        if lines.count == Self.mostLines { lines = [:] }
        lines[written] = line
        return line
    }

    private func draw(_ run: ScreenRun, color: UIColor, at point: CGPoint, _ context: CGContext) {
        let (text, cells) = (run.text, Int(run.cells))
        context.saveGState()
        color.setFill()
        // CoreText's y axis goes up.
        context.textMatrix = .identity
        context.translateBy(x: point.x, y: point.y + font.ascent)
        context.scaleBy(x: 1, y: -1)
        // The font's own letters are one cell wide each.
        if text.utf8.count == cells {
            context.textPosition = .zero
            CTLineDraw(line(text, of: run), context)
        } else {
            let characters = Array(text)
            var col = 0
            for (character, width) in zip(characters, cellWidths(of: characters, cells: cells)) {
                if character != " " {
                    let line = line(asLetter(character), of: run)
                    let room = CGFloat(width) * font.cell.width
                    let taken = CTLineGetTypographicBounds(line, nil, nil, nil)
                    // Centred in its cells; box drawing fills its cell and so
                    // starts at its edge.
                    let inset = width == 2 ? max((room - taken) / 2, 0) : 0
                    context.textPosition = CGPoint(
                        x: CGFloat(col) * font.cell.width + inset, y: 0)
                    CTLineDraw(line, context)
                }
                col += width
            }
        }
        context.restoreGState()
    }

    private func draw(_ cursor: Cursor, _ context: CGContext) {
        guard rows.indices.contains(cursor.row) else { return }
        let cell = font.cell
        let frame = CGRect(
            x: origin.x + CGFloat(cursor.col) * cell.width,
            y: origin.y + CGFloat(cursor.row) * cell.height, width: cell.width, height: cell.height)
        switch cursor.shape {
        case .bar:
            palette.foreground.setFill()
            context.fill(CGRect(x: frame.minX, y: frame.minY, width: 2, height: frame.height))
        case .underline:
            palette.foreground.setFill()
            context.fill(CGRect(x: frame.minX, y: frame.maxY - 2, width: frame.width, height: 2))
        case .block:
            palette.foreground.setFill()
            context.fill(frame)
            // The character under it, on the other's place.
            var col = 0
            for run in rows[cursor.row].runs {
                let cells = Int(run.cells)
                if cursor.col < col + cells {
                    context.saveGState()
                    context.clip(to: frame)
                    draw(
                        run, color: palette.background,
                        at: CGPoint(x: origin.x + CGFloat(col) * cell.width, y: frame.minY), context
                    )
                    context.restoreGState()
                    break
                }
                col += cells
            }
        }
    }
}
