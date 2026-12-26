import SwiftUI
import UIKit

/// The keys a phone's keyboard lacks, over it. Ctrl and Alt hold for the next
/// key, wherever that is typed.
struct KeyRow: View {
    let live: LiveTerminal
    let keys: [RowKey]
    /// The user pressed one of them.
    var touched: () -> Void = {}

    var body: some View {
        // All of them side by side where they fit, else on a line that moves.
        ViewThatFits(in: .horizontal) {
            caps(stretched: true)
            ScrollView(.horizontal, showsIndicators: false) { caps(stretched: false) }
        }
        .padding(.horizontal, Space.x8)
        .padding(.vertical, Space.x6)
    }

    private func caps(stretched: Bool) -> some View {
        HStack(spacing: Space.x6) {
            ForEach(keys.flatMap(\.caps), id: \.self) { cap in
                Button {
                    press(cap)
                } label: {
                    if let symbol = cap.symbol {
                        Icon(symbol, size: 18)
                    } else {
                        Text(verbatim: cap.label)
                    }
                }
                .buttonStyle(KeyStyle(on: isHeld(cap), stretches: stretched))
                .buttonRepeatBehavior(repeats(cap) ? .enabled : .disabled)
                .accessibilityLabel(Text(verbatim: cap.spoken ?? cap.label))
                .accessibilityAddTraits(isHeld(cap) ? .isSelected : [])
            }
        }
    }

    private func isHeld(_ cap: RowKey.Cap) -> Bool {
        cap.action == .ctrl && live.ctrl || cap.action == .alt && live.alt
    }

    private func repeats(_ cap: RowKey.Cap) -> Bool {
        if case .key(_, ctrl: false, _) = cap.action { true } else { false }
    }

    private func press(_ cap: RowKey.Cap) {
        switch cap.action {
        case .ctrl: live.ctrl.toggle()
        case .alt: live.alt.toggle()
        case .paste:
            touched()
            if let text = UIPasteboard.general.string { live.paste(text) }
        case .key(let name, let ctrl, let shift):
            touched()
            live.press(name, ctrl: ctrl, shift: shift)
        case .text(let text):
            touched()
            live.type(text)
        }
    }
}

private struct KeyStyle: ButtonStyle {
    var on = false
    /// Takes its share of the row's width.
    var stretches = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(.controlStrong)
            .lineLimit(1)
            .foregroundStyle(on ? Theme.onInk : Theme.ink)
            .fixedSize()
            .padding(.horizontal, stretches ? Space.x2 : Space.x10)
            .frame(minWidth: 34, maxWidth: stretches ? .infinity : nil, minHeight: Size.key)
            .background(
                on ? Theme.ink : configuration.isPressed ? Theme.fillPressed : Theme.fill,
                in: RoundedRectangle(cornerRadius: Radius.control)
            )
            .contentShape(Rectangle())
    }
}
