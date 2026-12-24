import SwiftUI

struct CheckView: View {
    @Environment(StashModel.self) private var model

    var body: some View {
        Page {
            VStack(spacing: 26) {
                Heading("Check before you start")
                HStack(alignment: .center, spacing: 14) {
                    side(from, "\(model.queue.count) \(model.queue.count == 1 ? "item" : "items"), \(formatBytes(model.totalSize))")
                    Image(systemName: "arrow.right").font(.system(size: 20, weight: .medium)).accessibilityLabel("to")
                    side(model.drive?.name ?? "No drive", to)
                }
                VStack(alignment: .leading, spacing: 10) {
                    Text("The originals on your Mac").font(.system(size: 14, weight: .medium)).padding(.bottom, 2)
                    choice("Keep them", "Your files end up in both places. No space is freed yet.", keep: true)
                    choice("Delete them and free up \(formatBytes(model.spaceToFree))", "Only after the copy has been checked.", keep: false)
                }
                if model.toDownload > 0 {
                    Label("\(formatBytes(model.toDownload)) of this is only in iCloud. Your Mac has to download it first, which can be slow. To speed it up, press Back, then right-click the folder in Finder and choose Download Now.", systemImage: "icloud.and.arrow.down")
                        .font(.system(size: 13))
                        .foregroundStyle(Color.warning)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                if let warning {
                    Label(warning, systemImage: "icloud")
                        .font(.system(size: 13))
                        .foregroundStyle(Color.warning)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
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
        case .sorted: return "Sorted into folders"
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
            VStack(spacing: 6) {
                Text(model.finished.title).font(.system(size: 28, weight: .semibold)).accessibilityAddTraits(.isHeader)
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
