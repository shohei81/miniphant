import Testing

@testable import SessionRules

@Test func recentFoldersComeBeforeTheOnesSessionsWorkIn() {
    let folders = sessionFolders(
        recent: ["/src/api", "/src/web"],
        working: ["/src/tools", nil, "/src/web/", "/src/api"])
    #expect(folders == ["/src/api", "/src/web", "/src/tools"])
}

@Test func foldersStopAtTheLimit() {
    let folders = sessionFolders(recent: ["/a", "/b"], working: ["/c"], limit: 2)
    #expect(folders == ["/a", "/b"])
}

@Test func aFolderOpenedAgainMovesToTheFront() {
    #expect(
        rememberingFolder("/src/web/", in: ["/src/api", "/src/web"]) == ["/src/web", "/src/api"])
    #expect(rememberingFolder("/", in: ["/a"], limit: 1) == ["/"])
}
