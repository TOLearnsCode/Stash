import SwiftUI

struct DriveView: View {
    @Environment(StashModel.self) private var model
    @State private var search = ""
    @State private var showHistory = Demo.showHistory

    private var groups: [(name: String, entries: [FfiArchiveEntry])] {
        guard let drive = model.drive else { return [] }
        let found = search.isEmpty ? model.entries : model.entries.filter {
            $0.name.localizedCaseInsensitiveContains(search) || $0.folder(on: drive).localizedCaseInsensitiveContains(search)
        }
        return Dictionary(grouping: found) { $0.folder(on: drive) }
            .map { (name: $0.key, entries: $0.value.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    var body: some View {
        if model.drive == nil {
            empty("externaldrive.badge.xmark", "No drive connected", "Plug in your drive to see what's on it.")
        } else if model.entries.isEmpty && model.past.isEmpty {
            empty("tray", "Nothing here yet", "Files you move will show up here.")
        } else {
            list
        }
    }

    private func empty(_ symbol: String, _ title: String, _ text: String) -> some View {
        VStack(spacing: 8) {
            Image(systemName: symbol).font(.system(size: 34)).foregroundStyle(Color.quiet).padding(.bottom, 6).accessibilityHidden(true)
            Text(title).font(.system(size: 20, weight: .semibold))
            Text(text).font(.system(size: 14)).foregroundStyle(Color.quiet)
        }
        .padding(28)
    }

    @ViewBuilder private var files: some View {
        LazyVStack(alignment: .leading, spacing: 20) {
            ForEach(groups, id: \.name) { group in
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 9) {
                        Image(systemName: "folder.fill").foregroundStyle(Color.pine).accessibilityHidden(true)
                        Text(group.name).font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
                    }
                    ForEach(group.entries) { EntryRow(entry: $0).padding(.leading, 28) }
                }
            }
        }
        if model.entries.isEmpty {
            Text("Nothing on the drive right now.").foregroundStyle(Color.quiet)
        } else if groups.isEmpty {
            Text("Nothing matches \"\(search)\".").foregroundStyle(Color.quiet)
        }
    }

    private var list: some View {
        Page {
            VStack(alignment: .leading, spacing: 22) {
                HStack(alignment: .firstTextBaseline) {
                    DriveName().font(.system(size: 24, weight: .semibold))
                    Spacer()
                    Text(model.driveFree).font(.system(size: 14)).foregroundStyle(Color.quiet)
                }
                HStack(spacing: 10) {
                    Button(showHistory ? "Show files" : "History") { showHistory.toggle() }.buttonStyle(.smallQuiet)
                    if !model.entries.isEmpty {
                        Button("Check my files") { model.recheck() }
                            .buttonStyle(.smallQuiet)
                            .help("Reads everything on the drive again to see that it's still fine")
                        Button("Tidy") { model.planTidying() }
                            .buttonStyle(.smallQuiet)
                            .disabled(model.isTidying)
                            .help("Sorts what's already on the drive into folders by type")
                    }
                    Spacer()
                    if let checked = model.checkedAt {
                        Text("All fine on \(checked.formatted(date: .abbreviated, time: .omitted))").font(.system(size: 12)).foregroundStyle(Color.quiet)
                    }
                }
                if let plan = model.tidyPlan { TidyPanel(plan: plan) }
                if !model.damaged.isEmpty {
                    Label("Some files on the drive have changed or can't be read. If you have another copy, use that and move it again.", systemImage: "exclamationmark.triangle")
                        .font(.system(size: 13)).foregroundStyle(Color.warning).fixedSize(horizontal: false, vertical: true)
                }
                if model.entries.count > 8 && !showHistory {
                    TextField("Search", text: $search).textFieldStyle(.roundedBorder).controlSize(.large)
                }
                if !model.message.isEmpty {
                    Label(model.message, systemImage: "checkmark.circle").font(.system(size: 13)).foregroundStyle(Color.pine)
                }
                if showHistory { HistoryList() } else { files }
            }
        } footer: {
            EmptyView()
        }
    }
}

/// What tidying will do, before it does it.
private struct TidyPanel: View {
    @Environment(StashModel.self) private var model
    let plan: [FfiTidyMove]
    @State private var showAll = false

    private var folders: [(name: String, items: [String])] {
        Dictionary(grouping: plan, by: \.folder)
            .map { (name: $0.key.replacingOccurrences(of: "/", with: " / "), items: $0.value.map { ($0.originalPath as NSString).lastPathComponent }) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Tidy \(plan.count) \(plan.count == 1 ? "thing" : "things")?").font(.system(size: 16, weight: .semibold)).accessibilityAddTraits(.isHeader)
            ForEach(showAll ? folders : Array(folders.prefix(5)), id: \.name) { folder in
                HStack(alignment: .firstTextBaseline, spacing: 16) {
                    Text(folder.name).font(.system(size: 13, weight: .medium)).frame(width: 150, alignment: .leading).lineLimit(1).truncationMode(.middle)
                    Text(folder.items.count > 3 ? "\(folder.items.prefix(2).joined(separator: ", ")) and \(folder.items.count - 2) more" : folder.items.joined(separator: ", "))
                        .font(.system(size: 13)).foregroundStyle(Color.quiet).lineLimit(2)
                }
            }
            if folders.count > 5 {
                Button(showAll ? "Show fewer" : "Show all \(folders.count) folders") { showAll.toggle() }.buttonStyle(.smallQuiet)
            }
            Text("Nothing is copied or deleted. Folders you named yourself stay as they are, and Put back still works.")
                .font(.system(size: 12)).foregroundStyle(Color.quiet).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                Button("Cancel") { model.tidyPlan = nil }.buttonStyle(.quiet).keyboardShortcut(.cancelAction)
                Button(model.isTidying ? "Tidying" : "Tidy up") { model.tidy() }
                    .buttonStyle(MainButtonStyle(wide: true)).keyboardShortcut(.defaultAction)
            }
            .disabled(model.isTidying)
        }
        .padding(18)
        .background(Color.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }
}

private struct EntryRow: View {
    @Environment(StashModel.self) private var model
    let entry: FfiArchiveEntry

    var body: some View {
        let onMac = entry.isAlsoOnMac
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 1) {
                Text(entry.name).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
                Text(detail(onMac)).font(.system(size: 12)).foregroundStyle(entry.missing || model.damaged[entry.originalPath] != nil ? Color.warning : Color.quiet)
            }
            Spacer()
            if entry.missing {
                Button("Take off list") { model.forget(entry) }
                    .buttonStyle(.smallQuiet)
                    .accessibilityLabel("Take \(entry.name) off the list")
            } else if !onMac {
                Button("Put back") { model.putBack(entry) }
                    .buttonStyle(.smallQuiet)
                    .accessibilityLabel("Put \(entry.name) back in \(entry.originalPlace)")
            }
        }
        .padding(.vertical, 9)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 1) }
        .contentShape(Rectangle())
        .contextMenu {
            if !entry.missing {
                Button("Show in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: entry.drivePath)])
                }
            }
        }
    }

    private func detail(_ onMac: Bool) -> String {
        if entry.missing { return "No longer on the drive. It was deleted outside Stash." }
        if let bad = model.damaged[entry.originalPath] {
            let names = bad.prefix(2).map { $0.isEmpty ? entry.name : ($0 as NSString).lastPathComponent }.joined(separator: ", ")
            return "\(bad.count) damaged or missing: \(names)"
        }
        var parts = [formatBytes(entry.sizeBytes)]
        if entry.isDirectory { parts.append("\(entry.fileCount.formatted()) files") }
        if !entry.leftOut.isEmpty {
            parts.append("without " + Set(entry.leftOut.map { ($0 as NSString).lastPathComponent }).sorted().joined(separator: " and "))
        }
        parts.append(onMac ? "also on your Mac" : "from \(entry.originalPlace)")
        return parts.joined(separator: ", ")
    }
}

/// What moved, when and where from, newest first.
private struct HistoryList: View {
    @Environment(StashModel.self) private var model
    @State private var limit = 60

    private struct Event: Identifiable {
        let id: String
        let date: Date
        let title: String
        let detail: String
        var entry: FfiArchiveEntry?
    }

    private var events: [Event] {
        func date(_ seconds: Int64) -> Date { Date(timeIntervalSince1970: TimeInterval(seconds)) }
        func name(_ path: String) -> String { (path as NSString).lastPathComponent }
        func place(_ path: String) -> String { Places.name(of: (path as NSString).deletingLastPathComponent) }
        var all = model.entries.map { entry in
            let onMac = entry.isAlsoOnMac
            return Event(id: "on " + entry.originalPath, date: entry.movedAt, title: "\(onMac ? "Copied" : "Moved") \(name(entry.originalPath))",
                         detail: "\(formatBytes(entry.sizeBytes)), from \(entry.originalPlace)", entry: onMac || entry.missing ? nil : entry)
        }
        for (i, past) in model.past.enumerated() {
            let size = formatBytes(past.sizeBytes)
            all.append(Event(id: "in \(i)", date: date(past.archivedAt), title: "Moved \(name(past.originalPath))", detail: "\(size), from \(place(past.originalPath))"))
            all.append(Event(id: "out \(i)", date: date(past.endedAt),
                             title: past.putBack ? "Put back \(name(past.originalPath))" : "Took \(name(past.originalPath)) off the list",
                             detail: past.putBack ? "\(size), to \(place(past.originalPath))" : "It was deleted outside Stash"))
        }
        return all.sorted { $0.date > $1.date }
    }

    var body: some View {
        let all = events
        let days = Dictionary(grouping: all.prefix(limit)) { Calendar.current.startOfDay(for: $0.date) }.sorted { $0.key > $1.key }
        LazyVStack(alignment: .leading, spacing: 20) {
            ForEach(days, id: \.key) { day, events in
                VStack(alignment: .leading, spacing: 2) {
                    Text(day.formatted(date: .long, time: .omitted)).font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
                    ForEach(events) { row($0) }
                }
            }
            if all.count > limit { Button("Show more") { limit += 100 }.buttonStyle(.smallQuiet) }
        }
    }

    private func row(_ event: Event) -> some View {
        HStack(spacing: 14) {
            Text(event.date.formatted(date: .omitted, time: .shortened))
                .font(.system(size: 12)).foregroundStyle(Color.quiet).monospacedDigit().frame(width: 58, alignment: .leading)
            VStack(alignment: .leading, spacing: 1) {
                Text(event.title).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
                Text(event.detail).font(.system(size: 12)).foregroundStyle(Color.quiet)
            }
            Spacer()
            if let entry = event.entry {
                Button("Put back") { model.putBack(entry) }
                    .buttonStyle(.smallQuiet)
                    .accessibilityLabel("Put \(entry.name) back in \(entry.originalPlace)")
            }
        }
        .padding(.vertical, 9)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 1) }
    }
}
