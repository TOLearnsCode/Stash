import Foundation

/// Brings files down from iCloud ahead of the copy, and takes each one off the
/// Mac again once it has been copied, which makes room for the next. The file
/// itself stays in iCloud the whole time. Only touches files that were not
/// downloaded when it started.
final class CloudDownloads: @unchecked Sendable {
    private let queue = DispatchQueue(label: "icloud", qos: .userInitiated)
    private var waiting: ArraySlice<(url: URL, size: UInt64)>
    /// Asked for and not yet cleared. Keyed the way the copy reports them.
    private var here: [String: UInt64] = [:]
    private var all: [String: UInt64]
    private var room: UInt64

    init(plans: [FfiAddPlan]) {
        let files = plans
            .flatMap { filesToDownload(path: $0.originalPath, leftOut: $0.leftOut) }
            .map { path -> (url: URL, size: UInt64) in
                let url = URL(fileURLWithPath: path)
                let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
                // Even a tiny file takes up a 4 KB block.
                return (url, UInt64(max(size, 4096)))
            }
            // The copy goes through them in this order too.
            .sorted { $0.size < $1.size }
        waiting = files[...]
        all = Dictionary(files.map { ($0.url.path, $0.size) }, uniquingKeysWith: { a, _ in a })
        room = roomForDownloads(path: NSHomeDirectory())
        queue.async { self.askForMore() }
    }

    /// macOS ignores this for a whole folder, so it goes file by file. What
    /// doesn't fit yet waits, or is fetched by the copy itself.
    private func askForMore() {
        while let next = waiting.first, next.size <= room {
            waiting.removeFirst()
            guard all[next.url.path] != nil else { continue }
            room -= next.size
            here[next.url.path] = next.size
            try? FileManager.default.startDownloadingUbiquitousItem(at: next.url)
        }
    }

    func copied(_ path: String) {
        queue.async {
            // Not one of ours: it was on the Mac before, so it stays.
            guard self.all.removeValue(forKey: path) != nil else { return }
            try? FileManager.default.evictUbiquitousItem(at: URL(fileURLWithPath: path))
            if let size = self.here.removeValue(forKey: path) { self.room += size }
            self.askForMore()
        }
    }

    /// After stopping or a problem: clears what came down but wasn't copied.
    func finish() {
        queue.async {
            self.waiting = []
            for path in self.here.keys { try? FileManager.default.evictUbiquitousItem(at: URL(fileURLWithPath: path)) }
            self.here = [:]
            self.all = [:]
        }
    }
}
