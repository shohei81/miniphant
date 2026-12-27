import Foundation
import GhosttyKit
import Testing

@testable import Miniphant

/// A view without libghostty's app has no surface: libghostty's calls are made
/// by hand.
@MainActor
private func surfaceView() -> GhosttySurfaceView {
    GhosttySurfaceView(runtime: nil) { _ in "" }
}

@MainActor
private func tellChildExited(_ view: GhosttySurfaceView) -> Bool {
    var action = ghostty_action_s()
    action.tag = GHOSTTY_ACTION_SHOW_CHILD_EXITED
    return view.perform(action)
}

/// Returns once everything put on the main queue so far ran.
@MainActor
private func mainQueue() async {
    await withCheckedContinuation { done in DispatchQueue.main.async { done.resume() } }
}

@MainActor
@Test func childExitIsToldOnceAndOutOfLibghosttysCall() async {
    let view = surfaceView()
    var exits = 0
    view.onExit = { exits += 1 }
    #expect(tellChildExited(view))
    // What libghostty calls when it wants the surface closed.
    view.childDidExit()
    #expect(exits == 0)
    await mainQueue()
    #expect(exits == 1)

    #expect(tellChildExited(view))
    await mainQueue()
    #expect(exits == 1)
}

@MainActor
@Test func closedSurfaceDoesNotTellOfItsChildsExit() async {
    let view = surfaceView()
    var exits = 0
    view.onExit = { exits += 1 }
    #expect(tellChildExited(view))
    view.close()
    await mainQueue()
    #expect(exits == 0)
}

@MainActor
@Test func pendingChildExitDoesNotKeepTheView() async {
    var exits = 0
    weak var gone: GhosttySurfaceView?
    autoreleasepool {
        let view = surfaceView()
        gone = view
        view.onExit = { exits += 1 }
        #expect(tellChildExited(view))
    }
    #expect(gone == nil)
    await mainQueue()
    #expect(exits == 0)
}
