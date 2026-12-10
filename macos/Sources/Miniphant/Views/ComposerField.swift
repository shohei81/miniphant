import AppKit
import SwiftUI

/// The composer: one pill field with a round button inside at the right.
/// The button sends what is typed; with nothing typed it stops the turn
/// that is running, in the same place and at the same size.
struct Composer: View {
    @Binding var text: String
    let placeholder: String
    let isEnabled: Bool
    /// A turn is running that can be stopped.
    var canStop = false
    /// Bumped to give the field the keyboard.
    let focusRequests: Int
    let onSend: () -> Void
    var onStop: () -> Void = {}
    @Environment(\.theme) private var theme

    var body: some View {
        ComposerShell {
            ComposerField(
                text: $text, isEnabled: isEnabled, focusRequests: focusRequests,
                onSend: onSend, onCancel: onStop
            )
            .overlay(alignment: .leading) {
                if text.isEmpty {
                    Text(placeholder)
                        .font(TextStyle.chat.font())
                        .foregroundStyle(theme.tertiary)
                        .lineLimit(1)
                        .frame(height: Size.send)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            SendButton(role: role) {
                if role == .stop {
                    onStop()
                } else {
                    onSend()
                }
            }
            .disabled(!isEnabled)
        }
    }

    private var role: SendButton.Role {
        if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return .send }
        return canStop ? .stop : .idle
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
    let onSend: () -> Void
    let onCancel: () -> Void
    @Environment(\.theme) private var theme

    private static let font = NSFont.systemFont(ofSize: TextStyle.chat.size)
    private static let lineHeight = NSLayoutManager().defaultLineHeight(for: font)
    /// One line of text is as tall as the round button beside it.
    private static let inset = NSSize(width: 0, height: (Size.send - lineHeight) / 2)
    private static let maxLines = 6.0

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
        if textView.string != text { textView.string = text }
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
        let text = max(layout.usedRect(for: container).height, Self.lineHeight)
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
