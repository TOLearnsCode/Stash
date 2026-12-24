import SwiftUI

struct RootView: View {
    @Environment(StashModel.self) private var model
    @Environment(\.colorScheme) private var colorScheme
    /// "light", "dark", or empty to follow the Mac.
    @AppStorage("appearance") private var appearance = ""

    var body: some View {
        @Bindable var model = model
        ZStack {
            Color.page.ignoresSafeArea()
            if model.screen == .moving, let progress = model.progress {
                MovingView(progress: progress)
                    .ignoresSafeArea()
            } else {
                VStack(spacing: 0) {
                    header
                    screen.frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .foregroundStyle(Color.ink)
        .tint(.pine)
        .preferredColorScheme(appearance == "dark" ? .dark : appearance == "light" ? .light : nil)
        .dropDestination(for: URL.self) { urls, _ in
            guard model.screen != .moving else { return false }
            model.add(urls)
            return true
        } isTargeted: { model.isDropping = $0 }
        .alert(model.problem?.title ?? "", isPresented: Binding(get: { model.problem != nil }, set: { if !$0 { model.problem = nil } })) {
            Button("OK") {}
        } message: {
            Text(model.problem?.message ?? "")
        }
        .alert("Something Was Interrupted", isPresented: Binding(get: { model.pending != nil && model.problem == nil }, set: { if !$0 { model.pending = nil } })) {
            Button("Clean Up") { model.cleanUpPending() }
            Button("Later", role: .cancel) {}
        } message: {
            Text("Stash was closed or the drive was unplugged before it finished. Your files are safe where they were. Cleaning up removes the half-finished copy.")
        }
        .onAppear { if Demo.folder == nil { model.refreshDrives() } }
        .task { await Demo.run(model) }
    }

    @ViewBuilder private var screen: some View {
        switch model.screen {
        case .add, .moving: AddView()
        case .check: CheckView()
        case .done: DoneView()
        case .clean: CleanView()
        case .drive: DriveView()
        }
    }

    private var header: some View {
        ZStack {
            HStack(spacing: 2) {
                tab("Move", selected: model.screen != .drive && model.screen != .clean) { model.screen = .add }
                tab("Free up space", selected: model.screen == .clean) { model.screen = .clean }
                tab("On my drive", selected: model.screen == .drive) {
                    model.refreshDrives()
                    model.screen = .drive
                }
            }
            .padding(3)
            .background(Color.soft, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            HStack {
                Spacer()
                RoundButton(symbol: "circle.righthalf.filled", label: colorScheme == .dark ? "Switch to light mode" : "Switch to dark mode") {
                    appearance = colorScheme == .dark ? "light" : "dark"
                }
                .contextMenu { Button("Match My Mac") { appearance = "" } }
            }
        }
        .padding(.horizontal, 22)
        .padding(.top, 4)
    }

    private func tab(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Color.ink)
                .padding(.horizontal, 20)
                .frame(minHeight: 32)
                .background(selected ? Color.tab : .clear, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Which drive is in use. A menu when there is a choice.
struct DriveName: View {
    @Environment(StashModel.self) private var model

    var body: some View {
        if model.drives.count > 1, let drive = model.drive {
            Menu(drive.name) {
                ForEach(model.drives, id: \.mountPath) { other in
                    Button(other.name) { model.choose(other) }
                }
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .accessibilityLabel("Drive: \(drive.name)")
        } else {
            Text(model.drive?.name ?? "No drive")
        }
    }
}
