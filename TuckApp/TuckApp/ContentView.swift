import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @Environment(TuckService.self) private var tuckService

    @State private var selectedEntry: FfiArchiveEntry?
    @State private var showingAddPicker = false
    @State private var pathsToAdd: [String] = []
    @State private var showingAddConfirm = false
    @State private var showingRestoreConfirm = false
    @State private var keepArchiveOnRestore = false

    var body: some View {
        NavigationSplitView {
            SidebarView(selectedEntry: $selectedEntry)
        } detail: {
            if let entry = selectedEntry {
                DetailView(
                    entry: entry,
                    showingRestoreConfirm: $showingRestoreConfirm,
                    keepArchiveOnRestore: $keepArchiveOnRestore
                )
            } else {
                ContentUnavailableView(
                    "No Selection",
                    systemImage: "archivebox",
                    description: Text("Select an archived item to view its details.")
                )
            }
        }
        .navigationSubtitle(tuckService.lastResult)
        .toolbar {
            ToolbarItem(placement: .automatic) {
                if tuckService.drives.count > 1 {
                    DrivePicker()
                } else if let drive = tuckService.selectedDrive {
                    HStack(spacing: 4) {
                        Image(systemName: "externaldrive.fill")
                        Text(drive.name)
                    }
                    .foregroundStyle(.secondary)
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    showingAddPicker = true
                } label: {
                    Label("Add", systemImage: "plus")
                }
                .disabled(tuckService.selectedDrive == nil || tuckService.isLoading)

                Button {
                    tuckService.refreshDrives()
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .disabled(tuckService.isLoading)
            }
        }
        .fileImporter(
            isPresented: $showingAddPicker,
            allowedContentTypes: [.item, .folder],
            allowsMultipleSelection: true
        ) { result in
            switch result {
            case .success(let urls):
                askToAdd(urls.map(\.path))
            case .failure(let error):
                tuckService.error = .init(title: "File Picker Error", message: error.localizedDescription)
            }
        }
        .confirmationDialog(
            pathsToAdd.count == 1 ? "Move \(fileName(pathsToAdd[0])) to your drive?" : "Move \(pathsToAdd.count) items to your drive?",
            isPresented: $showingAddConfirm
        ) {
            Button("Copy & Keep Originals") { add(keepOriginals: true) }
            Button("Move & Delete Originals", role: .destructive) { add(keepOriginals: false) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Originals are only deleted after the copy has been checked. If they are in iCloud, deleting them removes them from your other devices too.")
        }
        .confirmationDialog(
            "Restore \(selectedEntry.map { fileName($0.originalPath) } ?? "")?",
            isPresented: $showingRestoreConfirm
        ) {
            Button("Restore & Remove from Drive") {
                guard let entry = selectedEntry else { return }
                Task.detached {
                    await tuckService.restoreEntry(entry, keepArchive: false)
                }
                selectedEntry = nil
            }
            Button("Restore & Keep on Drive") {
                guard let entry = selectedEntry else { return }
                Task.detached {
                    await tuckService.restoreEntry(entry, keepArchive: true)
                }
                selectedEntry = nil
            }
            Button("Cancel", role: .cancel) {}
        }
        .overlay {
            if tuckService.isLoading, let progress = tuckService.currentProgress {
                ProgressOverlay(progress: progress)
            }
        }
        .alert(
            "Interrupted Operation",
            isPresented: Binding(
                get: { tuckService.pendingOperation != nil },
                set: { if !$0 { tuckService.pendingOperation = nil } }
            )
        ) {
            Button("Clean Up", role: .destructive) {
                tuckService.resolvePending()
            }
            Button("Ignore", role: .cancel) {
                tuckService.pendingOperation = nil
            }
        } message: {
            if let op = tuckService.pendingOperation {
                Text(pendingMessage(op))
            }
        }
        .alert(
            tuckService.error?.title ?? "Error",
            isPresented: Binding(
                get: { tuckService.error != nil },
                set: { if !$0 { tuckService.error = nil } }
            )
        ) {
            Button("OK") { tuckService.error = nil }
        } message: {
            Text(tuckService.error?.message ?? "")
        }
        .onAppear {
            tuckService.refreshDrives()
        }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            handleDrop(providers)
        }
    }

    private func handleDrop(_ providers: [NSItemProvider]) -> Bool {
        guard tuckService.selectedDrive != nil, !tuckService.isLoading else { return false }
        let group = DispatchGroup()
        let lock = NSLock()
        var paths: [String] = []
        for provider in providers {
            group.enter()
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { data, _ in
                defer { group.leave() }
                guard let data = data as? Data,
                      let url = URL(dataRepresentation: data, relativeTo: nil) else { return }
                lock.lock()
                paths.append(url.path)
                lock.unlock()
            }
        }
        group.notify(queue: .main) { askToAdd(paths) }
        return true
    }

    private func askToAdd(_ paths: [String]) {
        guard !paths.isEmpty else { return }
        pathsToAdd = paths
        showingAddConfirm = true
    }

    private func add(keepOriginals: Bool) {
        let paths = pathsToAdd
        Task.detached {
            await tuckService.addFiles(at: paths, keepOriginals: keepOriginals)
        }
    }
}

private func fileName(_ path: String) -> String {
    (path as NSString).lastPathComponent
}

private func pendingMessage(_ op: FfiPendingOperation) -> String {
    let kind: String
    switch op.kind {
    case .add: kind = "add"
    case .restore: kind = "restore"
    }
    let name = (op.originalPath as NSString).lastPathComponent
    return "A previous \(kind) operation for \"\(name)\" was interrupted. Clean up partial files to continue."
}
