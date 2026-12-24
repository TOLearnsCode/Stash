import SwiftUI

struct AddView: View {
    @Environment(StashModel.self) private var model
    @State private var showAll = false

    var body: some View {
        if model.queue.isEmpty {
            VStack(spacing: 18) {
                DropPanel()
                HStack(spacing: 6) {
                    if model.drive == nil {
                        Text("Plug in your drive to get started.")
                    } else {
                        Image(systemName: "externaldrive").accessibilityHidden(true)
                        DriveName()
                        Text(model.driveFree).foregroundStyle(Color.quiet)
                    }
                }
                .font(.system(size: 13))
            }
            .padding(28)
        } else {
            queue
        }
    }

    private var queue: some View {
        @Bindable var model = model
        return Page {
            VStack(alignment: .leading, spacing: 22) {
                HStack {
                    Heading("Ready to move")
                    Spacer()
                    RoundButton(symbol: "plus", label: "Add more files") { model.chooseFiles() }
                }
                LazyVStack(spacing: 0) {
                    // A long list would push the folder choice out of sight.
                    ForEach(showAll ? model.queue : Array(model.queue.prefix(4))) { item in
                        QueueRow(item: item)
                    }
                    if model.queue.count > 4 {
                        Button(showAll ? "Show fewer" : "Show all \(model.queue.count)") { showAll.toggle() }
                            .buttonStyle(.smallQuiet)
                            .padding(.top, 12)
                    }
                }
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 5) {
                        Text("Put them on")
                        DriveName()
                        Text("in")
                    }
                    .font(.system(size: 14, weight: .medium))
                    Picker("Folder", selection: $model.destination) {
                        Text("The same folders as on my Mac").tag(Destination.same)
                        Text("Sort them into folders for me").tag(Destination.sorted)
                        if !model.driveFolders.isEmpty {
                            Divider()
                            ForEach(model.driveFolders, id: \.self) { Text($0).tag(Destination.folder($0)) }
                        }
                        Divider()
                        Text("A new folder").tag(Destination.new)
                    }
                    .labelsHidden()
                    .controlSize(.large)
                    if model.destination == .new {
                        TextField("Folder name", text: $model.newFolderName)
                            .textFieldStyle(.roundedBorder)
                            .controlSize(.large)
                    }
                    if model.destination == .sorted { SortPreview() }
                }
            }
        } footer: {
            VStack(spacing: 8) {
                if let reason { Text(reason).font(.system(size: 13)).foregroundStyle(Color.quiet) }
                Button("Continue") { model.screen = .check }
                    .buttonStyle(MainButtonStyle(wide: true))
                    .keyboardShortcut(.defaultAction)
                    .disabled(reason != nil)
            }
        }
    }

    /// Why Continue can't be pressed yet.
    private var reason: String? {
        if model.drive == nil { return "Plug in your drive to continue." }
        if model.destination == .new { return model.newFolderProblem }
        return nil
    }
}

private struct QueueRow: View {
    @Environment(StashModel.self) private var model
    let item: QueueItem

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: item.isDirectory ? "folder" : "doc")
                .font(.system(size: 18))
                .foregroundStyle(Color.quiet)
                .frame(width: 24)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(item.name).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
                Text(item.place).font(.system(size: 12)).foregroundStyle(Color.quiet).lineLimit(1).truncationMode(.middle)
            }
            Spacer()
            Text(item.size.map(formatBytes) ?? "…").font(.system(size: 13)).foregroundStyle(Color.quiet).monospacedDigit()
            Button { model.remove(item) } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(Color.quiet)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Remove \(item.name)")
        }
        .padding(.vertical, 10)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 1) }
        .accessibilityElement(children: .contain)
    }
}

/// The big green target.
private struct DropPanel: View {
    @Environment(StashModel.self) private var model

    var body: some View {
        Button { model.chooseFiles() } label: {
            ZStack {
                Color(hex: 0x1D3B38)
                ForEach([(720.0, UInt32(0x234541)), (500, 0x2A504B), (320, 0x325C56), (172, 0x3C6A63)], id: \.0) { size, color in
                    Circle().fill(Color(hex: color)).frame(width: size, height: size)
                }
                .offset(y: -44)
                VStack(spacing: 22) {
                    Image(systemName: "plus")
                        .font(.system(size: 28, weight: .medium))
                        .foregroundStyle(Color(hex: 0x1D3B38))
                        .frame(width: 80, height: 80)
                        .background(Color(hex: 0xF3EFE6), in: Circle())
                    VStack(spacing: 4) {
                        Text("Drop files here").font(.system(size: 26, weight: .semibold))
                        Text("or press plus to choose from Finder").font(.system(size: 14)).foregroundStyle(Color(hex: 0xE3EBE8))
                    }
                    .foregroundStyle(.white)
                }
            }
            .frame(maxWidth: 560, maxHeight: 460)
            .clipShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Choose files to move")
    }
}

/// What sorting will do, before it does it.
private struct SortPreview: View {
    @Environment(StashModel.self) private var model

    private struct Group: Identifiable {
        let name: String
        var rows: [(name: String, count: Int)]
        var id: String { name }
    }

    private var groups: [Group] {
        var loose: [String: [String]] = [:]
        var series: [String: [String: Int]] = [:]
        var folders: [String] = []
        for (item, folder) in zip(model.queue, model.folders()) {
            guard let folder else {
                folders.append(item.name)
                continue
            }
            let parts = folder.split(separator: "/", maxSplits: 1).map(String.init)
            if parts.count == 2 {
                series[parts[0], default: [:]][parts[1], default: 0] += 1
            } else {
                loose[parts[0], default: []].append(item.name)
            }
        }
        var result = Set(loose.keys).union(series.keys).sorted().map { kind -> Group in
            var rows = (series[kind] ?? [:]).sorted { $0.key < $1.key }.map { (name: $0.key, count: $0.value) }
            let rest = loose[kind] ?? []
            if rest.count == 1 {
                rows.append((name: rest[0], count: 0))
            } else if !rest.isEmpty {
                rows.append((name: rows.isEmpty ? "All together" : "The rest, no subfolder", count: rest.count))
            }
            return Group(name: kind, rows: rows)
        }
        if !folders.isEmpty {
            var rows = folders.prefix(4).map { (name: $0, count: 0) }
            if folders.count > 4 { rows.append((name: "and \(folders.count - 4) more", count: 0)) }
            result.append(Group(name: "Kept as they are", rows: rows))
        }
        return result
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: 4) {
                    Text(group.name).font(.system(size: 14, weight: .semibold))
                    ForEach(Array(group.rows.enumerated()), id: \.offset) { _, row in
                        HStack {
                            Text(row.name).lineLimit(1).truncationMode(.middle)
                            Spacer()
                            if row.count > 0 { Text("\(row.count) files").foregroundStyle(Color.quiet) }
                        }
                        .font(.system(size: 13))
                        .padding(.leading, 16)
                    }
                }
            }
            Text("Five or more files with the same name get their own folder. Fewer than that stay together. Your folders and code projects are never split up.")
                .font(.system(size: 12))
                .foregroundStyle(Color.quiet)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }
}
