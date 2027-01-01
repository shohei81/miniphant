import MphantFFI
import SwiftUI
import UIKit

/// The text of a message: grows with it up to eight lines, then scrolls. A
/// text view, because SwiftUI's field cannot tell the keyboard's Return from
/// a line break an input method or a paste brings, nor take a picture that
/// is pasted.
struct MessageField: UIViewRepresentable {
    @Binding var text: String
    @Binding var focused: Bool
    /// Return sends; a line break then takes Shift or a paste.
    var returnSends = false
    let send: () -> Void
    let pastePictures: ([UIImage]) -> Void
    /// What was dropped on it that is no text.
    let takeFiles: ([DroppedFile]) -> Void
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.textScale) private var textScale
    @Environment(\.palette) private var palette
    @Environment(\.isEnabled) private var enabled

    private static let lines: CGFloat = 8

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> Field {
        let field = Field()
        field.delegate = context.coordinator
        field.textDropDelegate = context.coordinator
        field.backgroundColor = .clear
        field.textContainerInset = .zero
        field.textContainer.lineFragmentPadding = 0
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateUIView(_ field: Field, context: Context) {
        context.coordinator.field = self
        field.font = .systemFont(ofSize: TextRole.scaled(16, type) * textScale)
        field.textColor = uiColor(palette.ink)
        field.tintColor = uiColor(palette.accent)
        field.isEditable = enabled
        field.send = send
        field.pastePictures = pastePictures
        if field.returnKeyType != (returnSends ? .send : .default) {
            field.returnKeyType = returnSends ? .send : .default
            field.reloadInputViews()
        }
        // Not while an input method composes: it would lose its place.
        if field.text != text, field.markedTextRange == nil { field.text = text }
        guard focused != field.isFirstResponder else { return }
        let wanted = focused
        // Not while SwiftUI updates: the keyboard changes the layout.
        DispatchQueue.main.async {
            _ = wanted ? field.becomeFirstResponder() : field.resignFirstResponder()
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView field: Field, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        let needed = field.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let most = (field.font?.lineHeight ?? 20) * Self.lines
        field.isScrollEnabled = needed > most
        return CGSize(width: width, height: min(needed, most).rounded(.up))
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate, UITextDropDelegate {
        var field: MessageField

        init(_ field: MessageField) { self.field = field }

        func textViewDidChange(_ view: UITextView) { field.text = view.text }

        func textViewDidBeginEditing(_ view: UITextView) { field.focused = true }

        func textViewDidEndEditing(_ view: UITextView) { field.focused = false }

        func textView(
            _ view: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String
        ) -> Bool {
            guard field.returnSends, text == "\n", view.markedTextRange == nil else { return true }
            field.send()
            return false
        }

        /// A text file is attached as any other: only what was selected
        /// somewhere is written out.
        func textDroppableView(
            _ view: any UIView & UITextDroppable, proposalForDrop drop: any UITextDropRequest
        ) -> UITextDropProposal {
            let proposal = drop.suggestedProposal
            if DroppedFile.isOne(of: drop.dropSession.items.map(\.itemProvider)) {
                proposal.dropPerformer = .delegate
            }
            return proposal
        }

        func textDroppableView(
            _ view: any UIView & UITextDroppable, willPerformDrop drop: any UITextDropRequest
        ) {
            let providers = drop.dropSession.items.map(\.itemProvider)
            guard DroppedFile.isOne(of: providers) else { return }
            field.takeFiles(DroppedFile.reading(providers))
        }
    }

    final class Field: UITextView {
        var send: () -> Void = {}
        var pastePictures: ([UIImage]) -> Void = { _ in }

        override func becomeFirstResponder() -> Bool {
            AppLock.covers ? false : super.becomeFirstResponder()
        }

        /// With an attached keyboard, Command and Return send whatever Return
        /// alone does, and Shift and Return begin a line.
        override var keyCommands: [UIKeyCommand]? {
            [
                UIKeyCommand(input: "\r", modifierFlags: .command, action: #selector(sent)),
                UIKeyCommand(input: "\r", modifierFlags: .shift, action: #selector(broke)),
            ]
        }

        @objc private func sent() { send() }

        /// Put in rather than typed: the delegate would take it for Return.
        @objc private func broke() {
            guard let selectedTextRange else { return }
            replace(selectedTextRange, withText: "\n")
            delegate?.textViewDidChange?(self)
        }

        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            if action == #selector(paste(_:)), UIPasteboard.general.hasImages { return isEditable }
            return super.canPerformAction(action, withSender: sender)
        }

        override func paste(_ sender: Any?) {
            let board = UIPasteboard.general
            if !board.hasStrings, let pictures = board.images, !pictures.isEmpty {
                pastePictures(pictures)
            } else {
                super.paste(sender)
            }
        }
    }
}
