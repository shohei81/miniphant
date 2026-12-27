import AppKit
import Testing

@testable import Miniphant

/// The picker's query is typed with an input method: nothing half-written
/// reaches the desk, and nothing of the desk's disturbs it.
@MainActor
@Test func fieldLeavesInputMethodsAlone() async throws {
    let view = DeskFieldView(font: .systemFont(ofSize: 14))
    view.setFrameSize(NSSize(width: 300, height: 22))
    var typed: [String] = []
    view.onType = { typed.append($0) }
    view.field.stringValue = "~/"
    let window = NSWindow(
        contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: true)
    window.contentView = view
    for _ in 0..<20 where view.field.currentEditor() == nil { await Task.yield() }
    // It took the keyboard by itself, with the cursor behind what was there.
    let editor = try #require(view.field.currentEditor() as? NSTextView)
    #expect(editor.selectedRange == NSRange(location: 2, length: 0))

    editor.insertText("s", replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(typed == ["~/s"])

    editor.setMarkedText(
        "しょ", selectedRange: NSRange(location: 2, length: 0),
        replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(DeskField.isComposing(in: window))
    view.set("~/other")
    #expect(editor.string == "~/sしょ")
    #expect(typed == ["~/s"])

    editor.insertText("書類", replacementRange: NSRange(location: NSNotFound, length: 0))
    #expect(!DeskField.isComposing(in: window))
    #expect(typed == ["~/s", "~/s書類"])

    // `<Tab>` completed it: the cursor stands at the end.
    view.set("~/書類/")
    #expect(editor.string == "~/書類/")
    #expect(editor.selectedRange == NSRange(location: 5, length: 0))
}

/// With an input method for Japanese on, a command is found by its letters all
/// the same, and a file by its Japanese name.
@MainActor
@Test func aCommandsNameIsTypedPastTheInputMethod() async throws {
    let view = DeskFieldView(font: .systemFont(ofSize: 14))
    view.setFrameSize(NSSize(width: 300, height: 22))
    var typed: [String] = []
    view.onType = { typed.append($0) }
    let window = NSWindow(
        contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: true)
    window.contentView = view
    view.takeKeyboard()
    let editor = try #require(view.field.currentEditor() as? NSTextView)
    for letter in ["e", " "] { #expect(view.typeName(letter)) }
    #expect(typed == ["e", "e "])
    // The input method has what follows, and what it composes.
    #expect(!view.typeName("n"))
    #expect(view.typeName("3"))
    editor.selectedRange = NSRange(location: 1, length: 0)
    #expect(view.typeName("!"))
    #expect(typed.last == "e! 3")
    editor.setMarkedText(
        "し", selectedRange: NSRange(location: 1, length: 0),
        replacementRange: NSRange(location: 0, length: 0))
    #expect(!view.typeName("w"))
}
