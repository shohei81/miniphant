import AppKit
import SwiftUI

/// The composer: one raised card of two rows. The field is on top; under
/// it the control row: `+` and `leading` (a permission switch) at the left,
/// `trailing` (model and effort) at the right, then the round button,
/// which sends what is typed or, with nothing typed, stops the turn that is
/// running, in the same place and at the same size.
struct Composer<Leading: View, Trailing: View>: View {
    @Binding var text: String
    let placeholder: String
    let isEnabled: Bool
    /// A turn is running that can be stopped.
    var canStop = false
    /// Bumped to give the field the keyboard.
    let focusRequests: Int
    /// What `+` offers: commands, a call. No `+` when empty.
    var more: [MenuEntry] = []
    let onSend: () -> Void
    var onStop: () -> Void = {}
    /// How many lines tall the field is while it holds less.
    var minLines = 1
    @ViewBuilder var leading: Leading
    @ViewBuilder var trailing: Trailing
    @Environment(\.theme) private var theme

    var body: some View {
        ComposerShell {
            VStack(spacing: 0) {
                ComposerField(
                    text: $text, isEnabled: isEnabled, focusRequests: focusRequests,
                    minLines: minLines, onSend: onSend, onCancel: onStop
                )
                .overlay(alignment: .topLeading) {
                    if text.isEmpty {
                        Text(placeholder)
                            .font(TextStyle.chat.font())
                            .foregroundStyle(theme.tertiary)
                            .lineLimit(1)
                            .frame(height: ComposerField.lineHeight)
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .padding(.horizontal, Space.x18)
                .padding(.top, Space.x14)
                .padding(.bottom, Space.x6)
                HStack(spacing: Space.x4) {
                    if !more.isEmpty {
                        ComposerMore(entries: more)
                    }
                    leading
                    Spacer(minLength: 0)
                    trailing
                    SendButton(role: role) {
                        if role == .stop {
                            onStop()
                        } else {
                            onSend()
                        }
                    }
                    .disabled(!isEnabled)
                    .padding(.leading, Space.x4)
                }
                .padding(.horizontal, Space.x8)
                .padding(.bottom, Space.x8)
            }
        }
    }

    private var role: SendButton.Role {
        if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return .send }
        return canStop ? .stop : .idle
    }
}

extension Composer where Leading == EmptyView {
    init(
        text: Binding<String>, placeholder: String, isEnabled: Bool, canStop: Bool = false,
        focusRequests: Int, more: [MenuEntry] = [], onSend: @escaping () -> Void,
        onStop: @escaping () -> Void = {}, @ViewBuilder trailing: () -> Trailing
    ) {
        self.init(
            text: text, placeholder: placeholder, isEnabled: isEnabled, canStop: canStop,
            focusRequests: focusRequests, more: more, onSend: onSend, onStop: onStop,
            leading: { EmptyView() }, trailing: trailing)
    }
}

extension Composer where Leading == EmptyView, Trailing == EmptyView {
    init(
        text: Binding<String>, placeholder: String, isEnabled: Bool, canStop: Bool = false,
        focusRequests: Int, more: [MenuEntry] = [], onSend: @escaping () -> Void,
        onStop: @escaping () -> Void = {}
    ) {
        self.init(
            text: text, placeholder: placeholder, isEnabled: isEnabled, canStop: canStop,
            focusRequests: focusRequests, more: more, onSend: onSend, onStop: onStop,
            leading: { EmptyView() }, trailing: { EmptyView() })
    }
}

/// The composer's `+`: a 32 square control that opens a menu.
private struct ComposerMore: View {
    let entries: [MenuEntry]
    @ViewState private var anchor = MenuAnchor()

    var body: some View {
        Button {
            anchor.show(entries)
        } label: {
            Image(systemName: "plus")
                .font(.system(size: Size.icon, weight: .medium))
                .frame(width: Size.send)
        }
        .buttonStyle(ComposerControlStyle())
        .help("More")
        .accessibilityLabel("More")
        .background(MenuAnchorView(anchor: anchor))
    }
}

/// A control of the composer's lower row that opens a menu: its text in
/// secondary with a `⌄`, a fill on hover.
struct ComposerMenu: View {
    let title: String
    /// Says what the menu chooses, to VoiceOver and as its tooltip.
    let label: String
    /// On the fill, in ink: a select standing on its own, not in the
    /// composer's control row.
    var filled = false
    let entries: () -> [MenuEntry]
    @ViewState private var anchor = MenuAnchor()
    @Environment(\.theme) private var theme

    var body: some View {
        Button {
            anchor.show(entries())
        } label: {
            HStack(spacing: Space.x4) {
                Text(title)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(filled ? theme.ink : theme.secondary)
                Image(systemName: "chevron.down")
                    .font(.system(size: Space.x10, weight: .semibold))
            }
            .padding(.horizontal, filled ? Space.x12 : Space.x10)
            .frame(height: Size.send)
            .background(
                filled ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.control))
        }
        .buttonStyle(ComposerControlStyle())
        .help(label)
        .accessibilityLabel(label)
        .accessibilityValue(title)
        .background(MenuAnchorView(anchor: anchor))
    }
}

/// 32 tall, radius 12, secondary; a fill when hovered or pressed.
struct ComposerControlStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Face(configuration: configuration)
    }

    private struct Face: View {
        let configuration: Configuration
        @Environment(\.theme) private var theme
        @Environment(\.isEnabled) private var isEnabled
        @ViewState private var hovered = false

        var body: some View {
            configuration.label
                .font(TextStyle.body.font())
                .foregroundStyle(isEnabled && hovered ? theme.ink : theme.secondary)
                .lineLimit(1)
                .frame(height: Size.send)
                .background(background, in: RoundedRectangle(cornerRadius: Radius.control))
                .contentShape(RoundedRectangle(cornerRadius: Radius.control))
                .opacity(isEnabled ? 1 : Strength.dimmed)
                .onHover { hovered = $0 }
        }

        private var background: Color {
            guard isEnabled else { return .clear }
            if configuration.isPressed { return theme.fillPressed }
            return hovered ? theme.fill : .clear
        }
    }
}

/// The chat's text entry: Return sends, Shift-Return starts a new line, Esc
/// stops a running turn, and the field grows with its text up to a few
/// lines. An AppKit text view, because it leaves Return to an input method
/// that is still composing.
struct ComposerField: NSViewRepresentable {
    @Binding var text: String
    let isEnabled: Bool
    /// Bumped to give the field the keyboard.
    let focusRequests: Int
    var minLines = 1
    let onSend: () -> Void
    let onCancel: () -> Void
    @Environment(\.theme) private var theme

    private static let font = NSFont.systemFont(ofSize: TextStyle.chat.size)
    /// 14 / 24 text.
    static let lineHeight: CGFloat = 24
    private static let inset = NSSize.zero
    private static let maxLines = 10.0
    private static let paragraph: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = lineHeight
        style.maximumLineHeight = lineHeight
        return style
    }()
    /// Centres the text in its 24-point line.
    private static let baseline = (lineHeight - NSLayoutManager().defaultLineHeight(for: font)) / 2

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let textView = ComposerTextView()
        textView.delegate = context.coordinator
        textView.font = Self.font
        textView.isRichText = false
        textView.allowsUndo = true
        textView.drawsBackground = false
        textView.textContainerInset = Self.inset
        textView.defaultParagraphStyle = Self.paragraph
        textView.typingAttributes = [
            .font: Self.font, .paragraphStyle: Self.paragraph, .baselineOffset: Self.baseline,
        ]
        textView.textContainer?.lineFragmentPadding = 0
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = .width
        textView.textContainer?.widthTracksTextView = true
        textView.maxSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.setAccessibilityLabel("Message")

        let scrollView = NSScrollView()
        scrollView.documentView = textView
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        // Over the text, not beside it: the field keeps its width.
        scrollView.scrollerStyle = .overlay
        scrollView.borderType = .noBorder
        context.coordinator.focusRequests = focusRequests
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let textView = scrollView.documentView as? NSTextView else { return }
        if textView.string != text {
            textView.string = text
            textView.textStorage?.setAttributes(
                textView.typingAttributes,
                range: NSRange(location: 0, length: textView.textStorage?.length ?? 0))
        }
        textView.isEditable = isEnabled
        textView.isSelectable = isEnabled
        let ink = NSColor(theme.ink)
        textView.textColor = ink
        textView.insertionPointColor = ink
        if context.coordinator.focusRequests != focusRequests {
            context.coordinator.focusRequests = focusRequests
            textView.window?.makeFirstResponder(textView)
        }
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView scrollView: NSScrollView, context: Context
    ) -> CGSize? {
        guard let textView = scrollView.documentView as? NSTextView,
            let container = textView.textContainer, let layout = textView.layoutManager
        else { return nil }
        layout.ensureLayout(for: container)
        let text = max(layout.usedRect(for: container).height, Self.lineHeight * Double(minLines))
        let height = min(text, Self.lineHeight * Self.maxLines) + Self.inset.height * 2
        return CGSize(width: proposal.width ?? Size.sheet, height: height.rounded(.up))
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: ComposerField
        var focusRequests = 0

        init(_ parent: ComposerField) {
            self.parent = parent
        }

        func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? NSTextView else { return }
            parent.text = textView.string
        }

        func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertNewline(_:)):
                if (textView as? ComposerTextView)?.keyModifiers.contains(.shift) == true {
                    textView.insertNewlineIgnoringFieldEditor(nil)
                } else {
                    parent.onSend()
                }
                return true
            case #selector(NSResponder.cancelOperation(_:)):
                parent.onCancel()
                return true
            default:
                return false
            }
        }
    }
}

/// Remembers the modifiers of the key being handled, which the delegate's
/// command callback does not get.
private final class ComposerTextView: NSTextView {
    private(set) var keyModifiers: NSEvent.ModifierFlags = []

    override func keyDown(with event: NSEvent) {
        keyModifiers = event.modifierFlags
        super.keyDown(with: event)
    }
}
