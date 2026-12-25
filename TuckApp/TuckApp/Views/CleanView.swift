import SwiftUI

struct CleanView: View {
    @Environment(StashModel.self) private var model
    @State private var confirming = false

    private var cleaner: Cleaner { model.cleaner }

    var body: some View {
        @Bindable var cleaner = model.cleaner
        Group {
            if let progress = cleaner.progress {
                looking(progress)
            } else if let found = cleaner.found {
                results(found)
            } else {
                start
            }
        }
        .alert(cleaner.problem?.title ?? "", isPresented: Binding(get: { cleaner.problem != nil }, set: { if !$0 { cleaner.problem = nil } })) {
            Button("OK") {}
        } message: {
            Text(cleaner.problem?.message ?? "")
        }
        .alert("Move \(formatBytes(cleaner.chosenSize)) to the Bin?", isPresented: $confirming) {
            Button("Move to Bin", role: .destructive) { cleaner.moveToBin() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("You can put things back until you empty it." + (cleaner.inICloud ? " Some of this looks synced with iCloud, so it will go from your other devices too." : ""))
        }
    }

    private var start: some View {
        VStack(spacing: 10) {
            Image(systemName: "magnifyingglass").font(.system(size: 34)).foregroundStyle(Color.quiet).padding(.bottom, 6).accessibilityHidden(true)
            Text("See what's filling your Mac").font(.system(size: 22, weight: .semibold))
            Text("Finds old files, duplicates and leftovers from coding tools. It only looks. You choose what goes.")
                .font(.system(size: 14))
                .foregroundStyle(Color.quiet)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 380)
            Button("Look through my Mac") { cleaner.scan() }
                .buttonStyle(MainButtonStyle())
                .keyboardShortcut(.defaultAction)
                .padding(.top, 14)
        }
        .padding(28)
    }

    private func looking(_ progress: ProgressReporter) -> some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { _ in
            VStack(spacing: 10) {
                ProgressView().controlSize(.large).padding(.bottom, 8)
                Text(progress.snapshot.phase.isEmpty ? "Looking through your files" : progress.snapshot.phase)
                    .font(.system(size: 22, weight: .semibold))
                Text(progress.snapshot.file.isEmpty ? " " : progress.snapshot.file)
                    .font(.system(size: 13)).foregroundStyle(Color.quiet).lineLimit(1).truncationMode(.middle).frame(maxWidth: 380)
                Button(progress.isCancelled() ? "Stopping" : "Stop") { progress.cancel() }
                    .buttonStyle(.quiet)
                    .keyboardShortcut(.cancelAction)
                    .disabled(progress.isCancelled())
                    .padding(.top, 14)
            }
            .padding(28)
        }
    }

    private func results(_ found: FfiScan) -> some View {
        Page {
            VStack(alignment: .leading, spacing: 26) {
                HStack {
                    Heading("What's filling your Mac")
                    Spacer()
                    RoundButton(symbol: "arrow.clockwise", label: "Look again") { cleaner.scan() }
                }
                if !cleaner.message.isEmpty {
                    HStack {
                        Label(cleaner.message, systemImage: "checkmark.circle").font(.system(size: 13)).foregroundStyle(Color.pine)
                        Spacer()
                        Button("Open Bin") { cleaner.openBin() }.buttonStyle(.smallQuiet)
                    }
                }
                Section(title: "Safe to clear", about: "Tools make these again when they need them.", items: found.rebuildable) { item in
                    FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: item.canBin)
                }
                Section(title: "Your call", about: "Fine to clear if you don't need them any more.", items: found.choose) { item in
                    FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: true, locked: !item.canBin, why: item.note)
                }
                Section(title: "Not used in a while", about: "Untouched for at least 6 months. Good to move to your drive.", items: found.old) { item in
                    FoundRow(path: item.path, size: item.sizeBytes, detail: "Untouched for \(age(item.idleDays))", canTick: true)
                }
                Section(title: "Duplicates", about: "The same file more than once. One copy always stays.", items: found.duplicates) { group in
                    VStack(spacing: 0) {
                        ForEach(group.paths, id: \.self) { path in
                            FoundRow(path: path, size: group.sizeBytes, detail: Places.name(of: (path as NSString).deletingLastPathComponent),
                                     canTick: true, locked: cleaner.isLastCopy(path, in: group))
                        }
                    }
                }
                Section(title: "Big, but check first", about: "Stash leaves these alone. The notes say where to clear them.", items: found.check) { item in
                    FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: false)
                }
                if found.old.isEmpty && found.rebuildable.isEmpty && found.choose.isEmpty && found.duplicates.isEmpty && found.check.isEmpty {
                    Text("Nothing over 50 MB stood out.").font(.system(size: 14)).foregroundStyle(Color.quiet)
                }
                if found.unreadable > 0 {
                    Text("macOS kept \(found.unreadable.formatted()) places private, so they aren't counted. To include them, give Stash Full Disk Access in System Settings, Privacy & Security.")
                        .font(.system(size: 12)).foregroundStyle(Color.quiet).fixedSize(horizontal: false, vertical: true)
                }
            }
        } footer: {
            if !cleaner.ticked.isEmpty {
                HStack(spacing: 10) {
                    Text("\(formatBytes(cleaner.chosenSize)) ticked").font(.system(size: 14, weight: .medium)).monospacedDigit()
                    Spacer()
                    Button(cleaner.isBinning ? "Moving" : "Move to Bin") { confirming = true }
                        .buttonStyle(.quiet)
                        .disabled(cleaner.isBinning)
                    Button("Move to my drive") { model.moveTicked() }
                        .buttonStyle(MainButtonStyle())
                        .disabled(!cleaner.canMove || cleaner.isBinning)
                        .help(cleaner.canMove ? "" : "Untick the things in Safe to clear and Your call. They can go to the Bin, but not to a drive.")
                }
            }
        }
    }

    private func age(_ days: UInt64) -> String {
        days >= 730 ? "\(days / 365) years" : days >= 365 ? "over a year" : "\(days / 30) months"
    }
}

/// A titled list that shows the biggest few until asked for the rest.
private struct Section<Item, Row: View>: View {
    let title: String
    let about: String
    let items: [Item]
    @ViewBuilder let row: (Item) -> Row
    @State private var showAll = false

    var body: some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 16, weight: .semibold)).accessibilityAddTraits(.isHeader)
                Text(about).font(.system(size: 13)).foregroundStyle(Color.quiet).padding(.bottom, 4)
                LazyVStack(spacing: 0) {
                    ForEach(Array(items.prefix(showAll ? items.count : 4).enumerated()), id: \.offset) { _, item in row(item) }
                }
                if items.count > 4 {
                    Button(showAll ? "Show fewer" : "Show all \(items.count)") { showAll.toggle() }
                        .buttonStyle(.smallQuiet)
                        .padding(.top, 10)
                }
            }
        }
    }
}

private struct FoundRow: View {
    @Environment(StashModel.self) private var model
    let path: String
    var label: String?
    let size: UInt64
    let detail: String
    let canTick: Bool
    /// Can't be ticked right now: the last copy of a duplicate, or unsaved work.
    var locked = false
    var why = "One copy always stays"

    private var name: String { (path as NSString).lastPathComponent }

    var body: some View {
        let ticked = model.cleaner.ticked.contains(path)
        HStack(spacing: 14) {
            if canTick {
                Button { model.cleaner.toggle(path) } label: {
                    Image(systemName: ticked ? "checkmark.square.fill" : "square")
                        .font(.system(size: 18))
                        .foregroundStyle(ticked ? Color.pine : Color.edge)
                        .frame(width: 28, height: 32)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(locked)
                .opacity(locked ? 0.4 : 1)
                .accessibilityLabel(title)
                .accessibilityAddTraits(ticked ? .isSelected : [])
                .help(locked ? why : "")
                .accessibilityHint(locked ? why : "")
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
                Text(locked && why != detail ? "\(detail). This copy stays" : detail).font(.system(size: 12)).foregroundStyle(Color.quiet).lineLimit(2)
            }
            Spacer()
            Text(formatBytes(size)).font(.system(size: 13)).foregroundStyle(Color.quiet).monospacedDigit()
            Button {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
            } label: {
                Image(systemName: "arrow.up.forward.square")
                    .font(.system(size: 14))
                    .foregroundStyle(Color.quiet)
                    .frame(width: 28, height: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Show \(name) in Finder")
            .help("Show in Finder")
        }
        .padding(.vertical, 8)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 1) }
        .help(path)
    }

    /// "node_modules" alone says nothing, so name the project too.
    private var title: String {
        if let label { return appName(label) ?? label }
        let parent = ((path as NSString).deletingLastPathComponent as NSString).lastPathComponent
        return ["node_modules", ".next", "target", "Pods", ".venv", "venv"].contains(name) ? "\(parent) / \(name)" : name
    }

    /// Caches are named after an app's internal id, such as com.spotify.client.
    private func appName(_ id: String) -> String? {
        guard path.contains("/Library/Caches/"), let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) else { return nil }
        return app.deletingPathExtension().lastPathComponent
    }
}
