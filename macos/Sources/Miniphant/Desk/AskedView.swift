import MphantFFI
import SwiftUI

/// A card that asks: what it is, what it is about, and the answers. Nothing one
/// is asked to allow is cut: where it is too much for the window it scrolls,
/// with a row below that says how much is left, and the answers stay in place.
struct AskedView<Head: View, Matter: View, Foot: View>: View {
    /// Nothing is asked: only what stands at the foot is there. It is the same view
    /// then, and one who writes in it goes on when something is asked.
    var bare = false
    /// What it is about, by which another question begins at its top.
    let name: String
    let choices: [DeskCardChoice]
    let chosen: Int?
    /// What scrolls it down and up.
    let keys: DeskScrollKeys
    /// Where the keys sent it last.
    let move: DeskModel.CardMove?
    /// How tall it may be; what it is offered when nil.
    var room: AskedLayout.Room?
    /// Whether the end of what it is about is on show, whenever that changes.
    var onEnd: (Bool) -> Void = { _ in }
    let pick: (Int) -> Void
    @ViewBuilder let head: Head
    @ViewBuilder let matter: Matter
    @ViewBuilder let foot: Foot
    @Environment(\.appLanguage) private var lang
    @ViewState private var scroller = Scroller()
    /// How tall what it is about is, and how much of that is above and on show.
    @ViewState private var whole = CGRect.zero
    @ViewState private var shown: CGFloat = 0
    /// Whose sizes these two are: another question's are of no use to this one.
    @ViewState private var measured = (whole: "", shown: "")
    /// The same of the answers.
    @ViewState private var allAnswers = CGRect.zero
    @ViewState private var shownAnswers: CGFloat = 0

    var body: some View {
        AskedLayout(room: room) {
            if !bare {
                VStack(alignment: .leading, spacing: 0) { head }
                ScrollView {
                    VStack(alignment: .leading, spacing: AskedLayout.gap) { matter }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(ScrollerProbe(scroller: scroller))
                        .overlayScrollers()
                        .onGeometryChange(for: CGRect.self) {
                            $0.frame(in: .scrollView)
                        } action: {
                            whole = $0
                            measured.whole = name
                        }
                }
                .scrollBounceBehavior(.basedOnSize)
                .onGeometryChange(for: CGFloat.self, of: \.size.height) {
                    shown = $0
                    measured.shown = name
                }
                .id(name)
                more
                answers
                // Without it nobody knew that Refuse is there.
                SignRow(
                    key: nil,
                    says: allAnswers.maxY - shownAnswers < Space.x4
                        ? lang.t("More answers above", "上にも回答があります")
                        : lang.t("More answers below", "下にも回答があります")
                )
                .accessibilityHidden(allAnswers.height <= shownAnswers + 1)
            }
            VStack(alignment: .leading, spacing: AskedLayout.gap) { foot }
        }
        .onChange(of: move) { if let move = $1 { go(move.by) } }
        .onChange(of: read, initial: true) { if let read = $1 { onEnd(read.ends) } }
    }

    private struct Read: Equatable {
        let name: String
        let ends: Bool
    }

    private var read: Read? {
        guard measured == (name, name), whole.height > 0 else { return nil }
        return Read(name: name, ends: ends)
    }

    /// A rest of a point or two is nothing to read.
    private var ends: Bool { whole.maxY - shown < Space.x4 }

    /// How much is left to read; at the end, that this is it.
    private var more: some View {
        let lines = Int(((whole.maxY - shown) / TextStyle.chat.lineHeight).rounded(.up))
        let left = lang.t(lines == 1 ? "1 more line" : "\(lines) more lines", "あと\(lines)行")
        // Return reads on before it answers.
        let on = !ends && !keys.on.isEmpty
        return SignRow(
            key: ends ? keys.up : on ? keys.on : keys.down,
            says: ends
                ? lang.t("The end", "ここまで")
                : on ? lang.t("read on · \(left)", "続きを読む · \(left)") : left
        )
        .accessibilityHidden(whole.height <= shown + 1)
    }

    private var answers: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(choices.indices, id: \.self) { index in
                        ChoiceRow(
                            number: index + 1, choice: choices[index], chosen: index == chosen
                        ) { pick(index) }
                        .id(index)
                    }
                }
                .overlayScrollers()
                .onGeometryChange(for: CGRect.self) {
                    $0.frame(in: .scrollView)
                } action: {
                    allAnswers = $0
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .onGeometryChange(for: CGFloat.self, of: \.size.height) { shownAnswers = $0 }
            .onChange(of: chosen, initial: true) { if let at = $1 { proxy.scrollTo(at) } }
        }
        // The keys stand under the text, their rows' faces around them.
        .padding(.horizontal, -Space.x8)
    }

    private func go(_ by: DeskScroll) {
        switch by {
        case .lines(let count): scroller.scroll(by: CGFloat(count) * TextStyle.chat.lineHeight)
        case .halfPages(let count):
            // A whole page keeps the line that was cut at the edge.
            let kept = abs(count) > 1 ? TextStyle.chat.lineHeight : 0
            scroller.scroll(by: CGFloat(count) * scroller.half - CGFloat(count.signum()) * kept)
        case .top: scroller.scroll(by: -whole.height)
        case .bottom: scroller.scroll(by: whole.height)
        }
    }
}

/// Under what scrolls, what is out of sight of it, with the key that goes there.
private struct SignRow: View {
    let key: String?
    let says: String
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x6) {
            if let key, !key.isEmpty { KeyLabel(keys: key) }
            Text(says).monospacedDigit().lineLimit(1)
        }
        .font(TextStyle.detail.font())
        .foregroundStyle(theme.secondary)
        .frame(maxWidth: .infinity, minHeight: AskedLayout.sign, alignment: .bottomLeading)
        .overlay(alignment: .top) { Line() }
        .accessibilityElement(children: .combine)
    }
}

/// The parts of a card below each other: what it is, what it is about, how much
/// of that is left, the answers, that there are more, and what stands under them.
/// Or that alone.
struct AskedLayout: Layout {
    struct Room: Equatable {
        /// Of the card in its window, where what it is about is too long anyway.
        var usual: CGFloat
        /// Where that is what it takes to have all of it on show.
        var most: CGFloat
    }

    let room: Room?

    static let gap = Space.x10
    /// The row that says what is out of sight, with the line over it.
    static let sign: CGFloat = 26
    /// Six lines of what it is about, for which the card grows; three, for which
    /// the answers scroll, too; and one, in the smallest windows.
    private static let good: CGFloat = 132
    private static let least: CGFloat = 66
    private static let line: CGFloat = 22
    private static let answer: CGFloat = 32

    /// How tall what it is about and the answers are, beside what else stands
    /// there. What is not as tall as it is scrolls, with a sign under it.
    static func fit(
        matter: CGFloat, answers: CGFloat, rest: CGFloat, in room: Room
    ) -> (matter: CGFloat, answers: CGFloat) {
        // What was given is rounded to pixels.
        if matter + answers + rest <= room.most + 1 { return (matter, answers) }
        let row = sign + gap
        var left = room.most - rest - row
        let usual = room.usual - rest - row - answers
        var shown = min(matter, max(least, usual, min(good, left - answers)))
        if shown == matter { left += row }
        guard answers > left - shown + 1 else { return (shown, answers) }
        left -= row
        let some = max(answer, left - shown)
        shown = max(min(line, matter), min(shown, left - some))
        return (shown, some)
    }

    private func heights(of subviews: Subviews, width: CGFloat?, in room: Room) -> [CGFloat] {
        var heights = subviews.map {
            $0.sizeThatFits(.init(width: width, height: nil)).height
        }
        guard heights.count > 1 else { return heights }
        let (matter, answers) = (heights[1], heights[3])
        (heights[2], heights[4]) = (0, 0)
        let gaps = CGFloat(heights.filter { $0 > 0 }.count - 1) * Self.gap
        let fit = Self.fit(
            matter: matter, answers: answers, rest: heights[0] + heights[5] + gaps, in: room)
        (heights[1], heights[3]) = (fit.matter, fit.answers)
        heights[2] = fit.matter < matter ? Self.sign : 0
        heights[4] = fit.answers < answers ? Self.sign : 0
        return heights
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let offered = proposal.height ?? .infinity
        let room = room ?? Room(usual: offered * 0.75, most: offered)
        let heights = heights(of: subviews, width: proposal.width, in: room).filter { $0 > 0 }
        return CGSize(
            width: proposal.width ?? Size.requestCard,
            height: heights.reduce(0, +) + CGFloat(max(0, heights.count - 1)) * Self.gap)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let given = Room(usual: bounds.height, most: bounds.height)
        let heights = heights(of: subviews, width: bounds.width, in: given)
        var y = bounds.minY
        for (view, height) in zip(subviews, heights) {
            // Out of sight and out of reach.
            let x = height > 0 ? bounds.minX : bounds.minX + 10_000
            view.place(
                at: CGPoint(x: x, y: y), proposal: .init(width: bounds.width, height: height))
            if height > 0 { y += height + Self.gap }
        }
    }
}
