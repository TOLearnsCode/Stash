import SwiftUI

struct CheckView: View {
    @Environment(StashModel.self) private var model

    var body: some View {
        Page {
            VStack(spacing: 18) {
                Heading("Check before you start")
                HStack(alignment: .center, spacing: 14) {
                    side(from, "\(model.queue.count) \(model.queue.count == 1 ? "item" : "items"), \(formatBytes(model.sizeToCopy))")
                    Image(systemName: "arrow.right").font(.system(size: 20, weight: .medium)).accessibilityLabel("to")
                    side(model.drive?.name ?? "No drive", to)
                }
                VStack(alignment: .leading, spacing: 10) {
                    Text("The originals on your Mac").font(.system(size: 14, weight: .medium)).padding(.bottom, 2)
                    choice("Keep them", "Your files end up in both places. No space is freed yet.", keep: true)
                    choice("Delete them and free up \(formatBytes(model.spaceToFree))", "Only after the copy has been checked.", keep: false)
                }
                if !model.rebuildable.isEmpty { leaveOut }
                VStack(spacing: 8) {
                    if model.toDownload > 0 {
                        note("\(formatBytes(model.toDownload)) is only in iCloud and has to download first. \(speed)", "icloud.and.arrow.down")
                    }
                    if let warning { note(warning, "icloud") }
                }
            }
            .frame(maxWidth: .infinity)
        } footer: {
            HStack(spacing: 10) {
                Button("Back") { model.screen = .add }
                    .buttonStyle(.quiet)
                    .keyboardShortcut(.cancelAction)
                Button(model.keepOriginals ? "Copy" : "Move") { model.start() }
                    .buttonStyle(MainButtonStyle(wide: true))
                    .keyboardShortcut(.defaultAction)
                    .disabled(model.drive == nil || model.queue.isEmpty)
            }
        }
    }

    private var speed: String {
        let missing = model.spaceMissing
        return missing == 0 ? "That can be slow." : "Your Mac is nearly full, so it goes a bit at a time. Free up \(formatBytes(missing)) to speed it up."
    }

    private func note(_ text: String, _ symbol: String) -> some View {
        Label(text, systemImage: symbol)
            .font(.system(size: 13))
            .foregroundStyle(Color.warning)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var leaveOut: some View {
        @Bindable var model = model
        let found = model.rebuildable
        let names = Set(found.map(\.name)).sorted().joined(separator: " and ")
        let how = Set(found.map(\.how)).sorted().joined(separator: ", or ")
        let files = found.reduce(0) { $0 + $1.files }
        let size = formatBytes(found.reduce(0) { $0 + $1.sizeBytes })
        let gone = model.keepOriginals ? "" : " Deleted with the originals."
        return Toggle(isOn: $model.leaveOutRebuildable) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Leave out \(names)").font(.system(size: 14, weight: .medium))
                Text("Skips \(files.formatted()) files, \(size).\(gone) To get \(found.count == 1 ? "it" : "them") back, \(how).")
                    .font(.system(size: 13))
                    .foregroundStyle(Color.quiet)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .toggleStyle(.switch)
        .padding(17)
        .background(Color.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private func side(_ title: String, _ detail: String) -> some View {
        VStack(spacing: 2) {
            Text(title).font(.system(size: 14, weight: .medium)).multilineTextAlignment(.center).lineLimit(2)
            Text(detail).font(.system(size: 12)).foregroundStyle(Color.quiet).multilineTextAlignment(.center).lineLimit(2)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }

    private func choice(_ title: String, _ detail: String, keep: Bool) -> some View {
        let selected = model.keepOriginals == keep
        return Button { model.keepOriginals = keep } label: {
            HStack(alignment: .top, spacing: 14) {
                Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                    .font(.system(size: 18))
                    .foregroundStyle(selected ? Color.pine : Color.edge)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 14, weight: .medium))
                    Text(detail).font(.system(size: 13)).foregroundStyle(Color.quiet)
                }
                Spacer(minLength: 0)
            }
            .padding(17)
            .background(selected ? Color.selected : Color.page, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(selected ? Color.pine : Color.hairline, lineWidth: 1.5))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var from: String {
        let places = Set(model.queue.map(\.place)).sorted()
        return places.count > 2 ? "\(places.count) places on your Mac" : places.joined(separator: " and ")
    }

    private var to: String {
        switch model.destination {
        case .same: return "Same folders"
        case .sorted: return "Folders by type"
        case .folder(let name): return name
        case .new: return model.newFolderName
        }
    }

    private var warning: String? {
        guard !model.keepOriginals else { return nil }
        let synced = model.queue.filter(\.inICloud)
        guard let first = synced.first else { return nil }
        let what = synced.count == 1 ? "\(first.name) looks" : "\(synced.count) of these look"
        return "\(what) synced with iCloud. Deleting from your Mac also deletes from iCloud and your other devices."
    }
}

struct DoneView: View {
    @Environment(StashModel.self) private var model

    var body: some View {
        VStack(spacing: 28) {
            Image(systemName: "checkmark")
                .font(.system(size: 30, weight: .semibold))
                .foregroundStyle(Color.onPine)
                .frame(width: 76, height: 76)
                .background(Color.pine, in: Circle())
                .accessibilityHidden(true)
            if model.freed >= 1_000_000 {
                VStack(spacing: 0) {
                    Text(formatBytes(model.freed))
                        .font(.system(size: 54, weight: .semibold))
                        .monospacedDigit()
                        .contentTransition(.numericText())
                    Text("freed on your Mac").font(.system(size: 17, weight: .medium))
                }
                .accessibilityElement(children: .combine)
                .animation(.easeOut(duration: 0.3), value: model.freed)
            }
            VStack(spacing: 6) {
                if model.freed < 1_000_000 { Text(model.finished.title).font(.system(size: 28, weight: .semibold)).accessibilityAddTraits(.isHeader) }
                Text(model.finished.text).font(.system(size: 15)).foregroundStyle(Color.quiet)
                Text(model.finished.speed).font(.system(size: 13)).foregroundStyle(Color.quiet).monospacedDigit()
            }
            HStack(spacing: 10) {
                Button("Show on my drive") { model.screen = .drive }
                    .buttonStyle(MainButtonStyle())
                    .keyboardShortcut(.defaultAction)
                Button("Move more") { model.screen = .add }
                    .buttonStyle(.quiet)
            }
        }
        .padding(28)
    }
}
