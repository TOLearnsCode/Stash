import SwiftUI

struct DriveView: View {
    @Environment(StashModel.self) private var model
    @State private var search = ""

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
        } else if model.entries.isEmpty {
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

    private var list: some View {
        Page {
            VStack(alignment: .leading, spacing: 22) {
                HStack(alignment: .firstTextBaseline) {
                    DriveName().font(.system(size: 24, weight: .semibold))
                    Spacer()
                    Text(model.driveFree).font(.system(size: 14)).foregroundStyle(Color.quiet)
                }
                if model.entries.count > 8 {
                    TextField("Search", text: $search).textFieldStyle(.roundedBorder).controlSize(.large)
                }
                if !model.message.isEmpty {
                    Label(model.message, systemImage: "checkmark.circle").font(.system(size: 13)).foregroundStyle(Color.pine)
                }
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
                if groups.isEmpty { Text("Nothing matches \"\(search)\".").foregroundStyle(Color.quiet) }
            }
        } footer: {
            EmptyView()
        }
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
                Text(detail(onMac)).font(.system(size: 12)).foregroundStyle(entry.missing ? Color.warning : Color.quiet)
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
        let size = formatBytes(entry.sizeBytes)
        let files = entry.isDirectory ? "\(size), \(entry.fileCount) files" : size
        if !entry.leftOut.isEmpty {
            let names = Set(entry.leftOut.map { ($0 as NSString).lastPathComponent }).sorted().joined(separator: " and ")
            return "\(files), without \(names)\(onMac ? ", also on your Mac" : "")"
        }
        return onMac ? "\(files), also on your Mac" : files
    }
}
