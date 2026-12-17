import SwiftUI

@main
struct MiniphantApp: App {
    @ViewState private var model = AppModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView(model: model)
                .onChange(of: phase) { _, phase in
                    model.active = phase == .active
                    // Back in front, maybe on another network: try now
                    // rather than after the backoff.
                    if phase == .active { model.reconnectAll() }
                }
        }
    }
}
