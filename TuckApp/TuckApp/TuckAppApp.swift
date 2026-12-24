import SwiftUI

@main
struct TuckAppApp: App {
    @State private var tuckService = TuckService()

    init() {
        MovingPreview.renderIfAsked()
    }

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environment(tuckService)
        }
    }
}
