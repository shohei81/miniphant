import SwiftUI

@main
struct MiniphantApp: App {
    @ViewState private var model: AppModel
    @ViewState private var lock: AppLock
    @ViewState private var asks = AskWindow()
    @UIApplicationDelegateAdaptor private var menus: MenuMaker
    @Environment(\.scenePhase) private var phase

    init() {
        let model = AppModel()
        _model = ViewState(initialValue: model)
        _lock = ViewState(initialValue: AppLock(model.preferences))
    }

    var body: some Scene {
        WindowGroup {
            RootView(model: model)
                .onChange(of: phase, initial: true) { _, phase in
                    // Seen is only what is not behind the lock.
                    model.active = phase == .active && !lock.isLocked
                    lock.changed(to: phase)
                    switch phase {
                    case .active: model.cameBack()
                    case .background: model.wentAway()
                    default: break
                    }
                }
                .onChange(of: model.card?.id, initial: true) { asks.show(model.card, of: model) }
                .onOpenURL { model.open($0) }
                .onChange(of: lock.isLocked) { _, locked in
                    if !locked { model.active = phase == .active }
                }
        }
        .commands { Menus(model: model) }
    }
}
