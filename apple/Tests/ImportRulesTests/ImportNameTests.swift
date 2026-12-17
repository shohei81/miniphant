import Testing

@testable import ImportRules

@Test func replacingSendsTheConfirmedBotNotTheTypedName() {
    // The archive's `mail` is taken; `notes` was typed as another name,
    // then Replace “mail” confirmed.
    #expect(importName(typed: "notes", replacing: "mail") == "mail")
    #expect(importName(typed: nil, replacing: "mail") == "mail")
}

@Test func importingSendsTheTypedNameOrNone() {
    #expect(importName(typed: "notes", replacing: nil) == "notes")
    #expect(importName(typed: nil, replacing: nil) == nil)
}
