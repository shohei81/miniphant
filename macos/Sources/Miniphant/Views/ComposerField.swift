import AppKit
import SwiftUI

/// The chat's text entry: Return sends, Shift-Return starts a new line, and
/// the field grows with its text up to a few lines. An AppKit text view,
/// because it leaves Return to an input method that is still composing.
struct ComposerField: NSViewRepresentable {
    @Binding var text: String
    let isEnabled: Bool
    /// Bumped to give the field the keyboard.
    let focusRequests: Int
    let onSend: () -> Void

    private static let font = NSFont.preferredFont(forTextStyle: .body)
    private static let inset = NSSize(width: 4, height: 6)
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
        let line = layout.defaultLineHeight(for: Self.font)
        let text = max(layout.usedRect(for: container).height, line)
        let height = min(text, line * Self.maxLines) + Self.inset.height * 2
        return CGSize(width: proposal.width ?? 300, height: height.rounded(.up))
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
            guard selector == #selector(NSResponder.insertNewline(_:)) else { return false }
            if (textView as? ComposerTextView)?.keyModifiers.contains(.shift) == true {
                textView.insertNewlineIgnoringFieldEditor(nil)
            } else {
                parent.onSend()
            }
            return true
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
