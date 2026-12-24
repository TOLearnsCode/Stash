import SwiftUI

@main
struct StashApp: App {
    @State private var model = StashModel()

    var body: some Scene {
        Window("Stash", id: "main") {
            RootView()
                .environment(model)
                .frame(minWidth: 560, minHeight: 600)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 820, height: 700)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Add Files…") { model.chooseFiles() }
                    .keyboardShortcut("o")
                    .disabled(model.screen == .moving)
            }
        }
    }
}
