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
                tabs
                switch cleaner.tab {
                case .delete: deletable(found)
                case .move: movable(found)
                case .leave: fixed(found)
                }
                if found.unreadable > 0 {
                    Text("macOS kept \(found.unreadable.formatted()) places private, so they aren't counted. To include them, give Stash Full Disk Access in System Settings, Privacy & Security.")
                        .font(.system(size: 12)).foregroundStyle(Color.quiet).fixedSize(horizontal: false, vertical: true)
                }
            }
        } footer: {
            if !cleaner.chosen.isEmpty {
                HStack(spacing: 10) {
                    Text("\(formatBytes(cleaner.chosenSize)) ticked").font(.system(size: 14, weight: .medium)).monospacedDigit()
                    Spacer()
                    if cleaner.tab == .move {
                        Button(cleaner.isBinning ? "Moving" : "Move to Bin") { confirming = true }.buttonStyle(.quiet)
                        Button("Move to my drive") { model.moveTicked() }.buttonStyle(MainButtonStyle())
                    } else {
                        Button(cleaner.isBinning ? "Moving" : "Move to Bin") { confirming = true }.buttonStyle(MainButtonStyle())
                    }
                }
                .disabled(cleaner.isBinning)
            }
        }
    }

    private var tabs: some View {
        HStack(spacing: 8) {
            tab(.delete, "Can delete")
            tab(.move, "Can move")
            tab(.leave, "Leave alone")
        }
    }

    private func tab(_ tab: Cleaner.Tab, _ title: String) -> some View {
        let selected = cleaner.tab == tab
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        return Button { cleaner.tab = tab } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 13, weight: .medium))
                Text(formatBytes(cleaner.total(tab))).font(.system(size: 18, weight: .semibold)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.7)
            }
            .foregroundStyle(Color.ink)
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(selected ? Color.selected : Color.page, in: shape)
            .overlay(shape.strokeBorder(selected ? Color.pine : Color.hairline, lineWidth: 1.5))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder private func deletable(_ found: FfiScan) -> some View {
        let choose = found.choose.filter(\.canBin)
        Section(title: "Comes back by itself", about: "Tools make or download these again when they need them.", items: found.rebuildable) { item in
            FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: true)
        }
        Section(title: "If you don't need them", about: "Fine to delete, but have a look first.", items: choose) { item in
            FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: true)
        }
        Section(title: "Duplicates", about: "The same file more than once. One copy always stays.", items: found.duplicates) { group in
            VStack(spacing: 0) {
                ForEach(group.paths, id: \.self) { path in
                    FoundRow(path: path, size: group.sizeBytes, detail: Places.name(of: (path as NSString).deletingLastPathComponent),
                             canTick: true, locked: cleaner.isLastCopy(path, in: group))
                }
            }
        }
        if found.rebuildable.isEmpty && choose.isEmpty && found.duplicates.isEmpty { nothing }
    }

    @ViewBuilder private func movable(_ found: FfiScan) -> some View {
        Section(title: "Not used in a while", about: "Untouched for at least 6 months.", items: found.old) { item in
            FoundRow(path: item.path, size: item.sizeBytes, detail: "Untouched for \(age(item.idleDays))", canTick: true)
        }
        Section(title: "Left behind by tools", about: "If you use the tool again, put its folder back first.", items: found.leftover) { item in
            FoundRow(path: item.path, size: item.sizeBytes, detail: item.note, canTick: true)
        }
        if found.old.isEmpty && found.leftover.isEmpty { nothing }
    }

    @ViewBuilder private func fixed(_ found: FfiScan) -> some View {
        let locked = found.choose.filter { !$0.canBin }
        Section(title: "Has unsaved work, or macOS needs it", about: "Save or finish the work, then look again.", items: locked) { item in
            FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: false)
        }
        Section(title: "Apps and tools need these", about: "The notes say where to clear them, if you can.", items: found.check) { item in
            FoundRow(path: item.path, label: item.name, size: item.sizeBytes, detail: item.note, canTick: false)
        }
        if locked.isEmpty && found.check.isEmpty { nothing }
    }

    private var nothing: some View {
        Text("Nothing over 50 MB here.").font(.system(size: 14)).foregroundStyle(Color.quiet)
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
    /// The last copy of a duplicate.
    var locked = false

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
                .help(locked ? "One copy always stays" : "")
                .accessibilityHint(locked ? "One copy always stays" : "")
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
                Text(locked ? "\(detail). This copy stays" : detail).font(.system(size: 12)).foregroundStyle(Color.quiet).lineLimit(2)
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
