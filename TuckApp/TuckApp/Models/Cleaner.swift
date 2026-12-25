import AppKit
import SwiftUI

/// The "Free up space" screen: looks for what is using space, and keeps track
/// of what has been ticked. Nothing here deletes for good, only to the Bin.
@MainActor @Observable
final class Cleaner {
    var found: FfiScan?
    var ticked: Set<String> = []
    var progress: ProgressReporter?
    var problem: Problem?
    /// Shown after something went to the Bin.
    var message = ""
    var isBinning = false

    /// Files smaller than this aren't worth anyone's time.
    private static let minSize: UInt64 = 50_000_000
    static let oldDays: UInt64 = 180

    func scan(root: String? = nil) {
        guard progress == nil else { return }
        let reporter = ProgressReporter()
        progress = reporter
        message = ""
        Task.detached(priority: .userInitiated) {
            let result = Result { try scanForSpace(root: root, olderThanDays: Self.oldDays, minSize: Self.minSize, progress: reporter) }
            await MainActor.run {
                self.progress = nil
                switch result {
                case .success(let found):
                    self.found = found
                    self.ticked = []
                case .failure(FfiTuckError.Cancelled):
                    break
                case .failure(let error):
                    self.problem = Problem(title: "Couldn't Finish Looking", message: error.localizedDescription)
                }
            }
        }
    }

    // MARK: Ticking

    /// Ticked things, without anything that sits inside another ticked folder.
    var chosen: [String] {
        ticked.filter { path in !ticked.contains { path != $0 && path.hasPrefix($0 + "/") } }.sorted()
    }

    var chosenSize: UInt64 {
        guard let found else { return 0 }
        var sizes: [String: UInt64] = [:]
        for item in found.old + found.rebuildable + found.choose { sizes[item.path] = item.sizeBytes }
        for group in found.duplicates { for path in group.paths where sizes[path] == nil { sizes[path] = group.sizeBytes } }
        return chosen.reduce(0) { $0 + (sizes[$1] ?? 0) }
    }

    /// Things a tool makes again are not worth carrying to a drive.
    var canMove: Bool {
        let stays = Set((found?.rebuildable ?? []).map(\.path) + (found?.choose ?? []).map(\.path))
        return !ticked.isEmpty && ticked.isDisjoint(with: stays)
    }

    /// One copy always has to stay unticked.
    func isLastCopy(_ path: String, in group: FfiDuplicates) -> Bool {
        !ticked.contains(path) && group.paths.allSatisfy { $0 == path || ticked.contains($0) }
    }

    func toggle(_ path: String) {
        if ticked.remove(path) == nil { ticked.insert(path) }
    }

    // MARK: The Bin

    /// A file whose every copy would go to the Bin, if there is one.
    private func fileWithNoCopyLeft() -> String? {
        let going = chosen
        func goes(_ path: String) -> Bool { going.contains { path == $0 || path.hasPrefix($0 + "/") } }
        for group in found?.duplicates ?? [] where group.paths.contains(where: ticked.contains) {
            // A copy only counts if it is still there and still the same size.
            let safe = group.paths.contains { path in
                let size = (try? FileManager.default.attributesOfItem(atPath: path))?[.size] as? UInt64
                return !goes(path) && size == group.sizeBytes
            }
            if !safe { return (group.paths[0] as NSString).lastPathComponent }
        }
        return nil
    }

    var inICloud: Bool { chosen.contains { syncedByIcloud(path: $0) } }

    func moveToBin() {
        if let name = fileWithNoCopyLeft() {
            problem = Problem(title: "Keep One Copy", message: "This would put every copy of \(name) in the Bin. Untick one of them.")
            return
        }
        let paths = chosen
        let size = chosenSize
        isBinning = true
        Task.detached(priority: .userInitiated) {
            var stuck: [String] = []
            do {
                // An AI model is several files, some of them shared.
                for item in try partsToBin(paths: paths) {
                    do {
                        for part in item.parts {
                            try FileManager.default.trashItem(at: URL(fileURLWithPath: part), resultingItemURL: nil)
                        }
                    } catch {
                        stuck.append(item.path)
                    }
                }
            } catch {
                var why = error.localizedDescription
                if case let FfiTuckError.Other(message) = error { why = message }
                let text = why
                await MainActor.run {
                    self.isBinning = false
                    self.problem = Problem(title: "Nothing Was Moved", message: text)
                }
                return
            }
            let left = stuck
            await MainActor.run {
                self.isBinning = false
                self.remove(paths.filter { !left.contains($0) })
                if left.isEmpty {
                    self.message = "\(formatBytes(size)) moved to the Bin. Empty it to get the space back."
                } else {
                    let names = left.prefix(3).map { ($0 as NSString).lastPathComponent }.joined(separator: ", ")
                    self.problem = Problem(title: "Some Things Are Still There", message: "These couldn't be moved to the Bin: \(names).")
                }
            }
        }
    }

    /// Takes paths, and anything inside them, off the list.
    func remove(_ paths: [String]) {
        guard var now = found else { return }
        func gone(_ path: String) -> Bool { paths.contains { path == $0 || path.hasPrefix($0 + "/") } }
        now.old.removeAll { gone($0.path) }
        now.rebuildable.removeAll { gone($0.path) }
        now.choose.removeAll { gone($0.path) }
        now.duplicates = now.duplicates.compactMap { group in
            let rest = group.paths.filter { !gone($0) }
            return rest.count > 1 ? FfiDuplicates(sizeBytes: group.sizeBytes, paths: rest) : nil
        }
        found = now
        ticked = ticked.filter { !gone($0) }
    }

    func openBin() {
        NSWorkspace.shared.open(FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".Trash"))
    }
}
