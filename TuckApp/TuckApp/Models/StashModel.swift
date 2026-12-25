import AppKit
import SwiftUI

/// Something waiting to be moved.
struct QueueItem: Identifiable, Equatable {
    let path: String
    let isDirectory: Bool
    let inICloud: Bool
    /// Nil while it is being worked out.
    var size: UInt64?
    /// How much of it is only in iCloud and has to be downloaded first.
    var toDownload: UInt64 = 0
    /// Folders like node_modules, which a tool can make again.
    var rebuildable: [FfiRebuildable] = []

    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var place: String { Places.name(of: (path as NSString).deletingLastPathComponent) }
}

/// Where on the drive the queue goes.
enum Destination: Hashable {
    case same, sorted, folder(String), new
}

struct Problem {
    let title: String
    let message: String
}

@MainActor @Observable
final class StashModel {
    enum Screen { case add, check, moving, done, clean, drive }

    var screen = Screen.add
    /// Files are being dragged over the window.
    var isDropping = false
    let cleaner = Cleaner()
    var drives: [FfiDriveInfo] = []
    var drive: FfiDriveInfo?
    var entries: [FfiArchiveEntry] = []
    /// What used to be on the drive.
    var past: [FfiPastEntry] = []
    /// When every file on the drive was last found to be fine.
    var checkedAt: Date?
    /// Files that went bad on the drive, by the item they belong to.
    var damaged: [String: [String]] = [:]
    /// Folders already on the drive that files can go into.
    var driveFolders: [String] = []
    var queue: [QueueItem] = []
    var destination = Destination.sorted
    var newFolderName = ""
    var keepOriginals = true
    var leaveOutRebuildable = false
    var progress: ProgressReporter?
    var problem: Problem?
    var pending: FfiPendingOperation?
    /// Shown on the drive screen after something was put back.
    var message = ""
    /// What the finished screen says.
    var finished = (title: "", text: "", speed: "")
    /// What tidying the drive would do, while the person decides.
    var tidyPlan: [FfiTidyMove]?
    var isTidying = false
    /// Space the last move gave back, measured. Zero if there is none to show.
    var freed: UInt64 = 0

    @ObservationIgnored private var observers: [NSObjectProtocol] = []

    init() {
        for name in [NSWorkspace.didMountNotification, NSWorkspace.didUnmountNotification, NSWorkspace.didRenameVolumeNotification] {
            observers.append(NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.refreshDrives() }
            })
        }
    }

    // MARK: Drives

    func refreshDrives() {
        guard screen != .moving else { return }
        do {
            // Installers mount as read-only drives. They are no use here.
            drives = try listDrives().filter { drive in
                let values = try? URL(fileURLWithPath: drive.mountPath).resourceValues(forKeys: [.volumeIsReadOnlyKey])
                return values?.volumeIsReadOnly != true
            }
        } catch {
            show(error, title: "Couldn't Look for Drives")
        }
        let wanted = drive?.name ?? UserDefaults.standard.string(forKey: "drive")
        choose(drives.first { $0.name == wanted } ?? drives.first)
    }

    func choose(_ new: FfiDriveInfo?) {
        if new?.name != drive?.name {
            destination = .sorted
            message = ""
            damaged = [:]
            tidyPlan = nil
        }
        drive = new
        if let new { UserDefaults.standard.set(new.name, forKey: "drive") }
        loadDrive()
    }

    func loadDrive() {
        guard let drive else {
            entries = []
            past = []
            checkedAt = nil
            driveFolders = []
            pending = nil
            return
        }
        do {
            pending = try loadPending(driveRoot: drive.rootPath)
            let record = try loadRecord(driveRoot: drive.rootPath)
            entries = record.entries
            past = record.past
            checkedAt = record.checkedAt.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        } catch {
            show(error, title: "Couldn't Read the Drive")
        }
        let contents = try? FileManager.default.contentsOfDirectory(
            at: URL(fileURLWithPath: drive.rootPath), includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
        driveFolders = (contents ?? [])
            .filter { (try? $0.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true && $0.lastPathComponent != "Users" }
            .map(\.lastPathComponent)
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    func cleanUpPending() {
        guard let drive else { return }
        do {
            try cleanupPending(driveRoot: drive.rootPath)
            loadDrive()
        } catch {
            show(error, title: "Couldn't Clean Up")
        }
    }

    var driveFree: String {
        guard let drive, let values = try? URL(fileURLWithPath: drive.mountPath).resourceValues(forKeys: [.volumeAvailableCapacityKey]),
              let free = values.volumeAvailableCapacity else { return "" }
        return "\(formatBytes(UInt64(max(0, free)))) free"
    }

    private var macFree: String {
        let values = try? FileManager.default.homeDirectoryForCurrentUser.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return formatBytes(UInt64(max(0, values?.volumeAvailableCapacityForImportantUsage ?? 0)))
    }

    // MARK: Choosing files

    func chooseFiles() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        panel.message = "Choose the files and folders to move"
        if panel.runModal() == .OK { add(panel.urls) }
    }

    func add(_ urls: [URL]) {
        guard screen != .moving else { return }
        screen = .add
        for url in urls where url.isFileURL {
            let path = url.resolvingSymlinksInPath().path
            // A folder already covers everything inside it.
            if queue.contains(where: { path == $0.path || path.hasPrefix($0.path + "/") }) { continue }
            queue.removeAll { $0.path.hasPrefix(path + "/") }
            var isDirectory: ObjCBool = false
            guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory) else { continue }
            queue.append(QueueItem(path: path, isDirectory: isDirectory.boolValue, inICloud: syncedByIcloud(path: path)))
            Task.detached {
                let size = try? pathSize(path: path)
                let toDownload = sizeToDownload(path: path)
                let rebuildable = findRebuildable(path: path)
                await MainActor.run {
                    if let i = self.queue.firstIndex(where: { $0.path == path }) {
                        self.queue[i].size = size ?? 0
                        self.queue[i].toDownload = toDownload
                        self.queue[i].rebuildable = rebuildable
                    }
                }
            }
        }
    }

    /// Takes what is ticked on the "Free up space" screen to the move list.
    func moveTicked() {
        let paths = cleaner.chosen
        cleaner.ticked.subtract(paths)
        add(paths.map { URL(fileURLWithPath: $0) })
    }

    func remove(_ item: QueueItem) {
        queue.removeAll { $0.id == item.id }
    }

    var totalSize: UInt64 { queue.reduce(0) { $0 + ($1.size ?? 0) } }
    var rebuildable: [FfiRebuildable] { queue.flatMap(\.rebuildable) }
    private var leftOut: [FfiRebuildable] { leaveOutRebuildable ? rebuildable : [] }
    var sizeToCopy: UInt64 { totalSize - min(totalSize, leftOut.reduce(0) { $0 + $1.sizeBytes }) }
    private var onlyInICloud: UInt64 { queue.reduce(0) { $0 + $1.toDownload } }
    var toDownload: UInt64 { onlyInICloud - min(onlyInICloud, leftOut.reduce(0) { $0 + $1.toDownload }) }
    /// How much more free space would let every download start at once.
    var spaceMissing: UInt64 { toDownload - min(toDownload, roomForDownloads(path: NSHomeDirectory())) }
    /// Files that are only in iCloud take no space on the Mac.
    var spaceToFree: UInt64 { totalSize - min(totalSize, onlyInICloud) }

    var newFolderProblem: String? {
        let name = newFolderName.trimmingCharacters(in: .whitespaces)
        if name.isEmpty { return "Give the folder a name." }
        if name.hasPrefix(".") || name.contains(where: { "/:\\".contains($0) }) { return "Use a name without / : \\ or a dot at the start." }
        return nil
    }

    /// The folder on the drive for each queued item. Nil mirrors the Mac.
    func folders() -> [String?] {
        switch destination {
        case .same: return queue.map { _ in nil }
        case .folder(let name): return queue.map { _ in name }
        case .new: return queue.map { _ in newFolderName.trimmingCharacters(in: .whitespaces) }
        case .sorted: return sortPaths(paths: queue.map(\.path), onDrive: filesInTypeFolders)
        }
    }

    /// Names that new files can form a group with. Folders that the person
    /// named are their own business.
    private var filesInTypeFolders: [String] {
        guard let drive else { return [] }
        let queued = Set(queue.map(\.path))
        return entries.filter { entry in
            let inside = entry.drivePath.dropFirst(drive.rootPath.count).split(separator: "/").first.map(String.init) ?? ""
            return !entry.isDirectory && !entry.missing && !queued.contains(entry.originalPath)
                && ["Users", "Images", "Videos", "Audio", "Documents", "Other"].contains(inside)
        }.map { ($0.originalPath as NSString).lastPathComponent }
    }

    // MARK: Tidying

    /// Works out what would move, for the person to agree to first.
    func planTidying() {
        guard let drive else { return }
        message = ""
        do {
            let moves = try planTidy(drive: drive)
            if moves.isEmpty { message = "Everything is already tidy." } else { tidyPlan = moves }
        } catch {
            show(error, title: "Couldn't Look at the Drive")
        }
    }

    func tidy() {
        guard let drive, let plan = tidyPlan else { return }
        isTidying = true
        Task.detached {
            let result = Result { try tidyDrive(drive: drive) }
            await MainActor.run {
                self.isTidying = false
                self.tidyPlan = nil
                switch result {
                case .success(let stuck) where stuck.isEmpty:
                    self.message = "Tidied up. \(plan.count) \(plan.count == 1 ? "thing" : "things") moved."
                case .success(let stuck):
                    let names = stuck.prefix(3).map { ($0 as NSString).lastPathComponent }.joined(separator: ", ")
                    self.problem = Problem(title: "Some Things Stayed Put", message: "These couldn't be moved, and are safe where they were: \(names).")
                case .failure(let error):
                    self.show(error, title: "Couldn't Finish Tidying")
                }
                self.loadDrive()
            }
        }
    }

    // MARK: Moving

    func start() {
        guard let drive, !queue.isEmpty else { return }
        let jobs = zip(queue.map(\.path), folders()).map { (path: $0, folder: $1) }
        let keep = keepOriginals
        let leaveOut = leaveOutRebuildable && !rebuildable.isEmpty
        let total = sizeToCopy
        let freeBefore = Self.macFreeNow
        let expected = spaceToFree
        let reporter = begin()
        Task.detached {
            do {
                let started = Date()
                let kept = try Self.move(jobs, to: drive, keep: keep, leaveOut: leaveOut, reporter: reporter)
                let speed = Self.speed(total, since: started)
                await Self.showFinish(reporter)
                await MainActor.run {
                    if !kept { self.cleaner.remove(jobs.map(\.path)) }
                    self.queue = []
                    self.destination = .sorted
                    self.newFolderName = ""
                    self.leaveOutRebuildable = false
                    self.finished = (
                        kept ? "Copied" : "Moved",
                        kept ? "Your originals are still on your Mac." : "Your Mac now has \(self.macFree) free.",
                        speed
                    )
                    self.freed = 0
                    self.end(.done)
                    if !kept { self.measureFreed(since: freeBefore, expected: expected) }
                }
            } catch {
                await MainActor.run {
                    self.end(.check)
                    self.show(error, title: "Nothing Was Moved")
                }
            }
        }
    }

    /// Returns whether the originals were kept.
    nonisolated private static func move(_ jobs: [(path: String, folder: String?)], to drive: FfiDriveInfo, keep: Bool, leaveOut: Bool, reporter: ProgressReporter) throws -> Bool {
        var plans: [FfiAddPlan] = []
        var copiedBefore: [String] = []
        for job in jobs {
            do {
                plans.append(try planAdd(path: job.path, drive: drive, folder: job.folder, leaveOut: leaveOut))
            } catch FfiTuckError.AlreadyExists {
                copiedBefore.append(job.path)
            }
        }
        // Copied earlier with the originals kept. If both are still the same,
        // there is nothing to copy. Checked first, so a problem stops everything.
        for path in copiedBefore where try !matchesArchive(path: path, drive: drive, ignoreLeftOut: leaveOut, progress: reporter) {
            let name = (path as NSString).lastPathComponent
            throw FfiTuckError.Other(message: "The copy of \(name) already on the drive isn't the same as the one on your Mac. Rename yours to keep both.")
        }
        if !plans.isEmpty {
            let downloads = CloudDownloads(plans: plans)
            reporter.downloads = downloads
            defer { downloads.finish() }
            try executeBatch(plans: plans, progress: reporter)
        }
        if keep || reporter.isCancelled() { return true }

        reporter.tidy()
        var stuck: [String] = []
        for path in plans.map(\.originalPath) + copiedBefore {
            do { try deleteLocal(path: path) } catch { stuck.append((path as NSString).lastPathComponent) }
        }
        if !stuck.isEmpty {
            throw LeftBehind(names: stuck)
        }
        return false
    }

    /// Really free right now, without what macOS could clear if it had to.
    nonisolated static var macFreeNow: UInt64 {
        let home = FileManager.default.homeDirectoryForCurrentUser
        let free = (try? home.resourceValues(forKeys: [.volumeAvailableCapacityKey]))?.volumeAvailableCapacity ?? 0
        return UInt64(max(0, free))
    }

    /// Compares free space with before the move. macOS gives space back a
    /// little after files are deleted, so this keeps looking for a while.
    private func measureFreed(since before: UInt64, expected: UInt64) {
        Task {
            for _ in 0..<20 where screen == .done {
                let now = Self.macFreeNow
                freed = max(freed, now - min(now, before))
                let late = expected > 10_000_000 && freed < expected / 2
                finished.text = late
                    ? "macOS can take a while to give all the space back. Your Mac has \(macFree) free."
                    : "Your Mac now has \(macFree) free."
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    func putBack(_ entry: FfiArchiveEntry) {
        guard let drive else { return }
        let reporter = begin()
        Task.detached {
            do {
                let started = Date()
                try restoreItem(path: entry.originalPath, drive: drive, progress: reporter)
                let speed = Self.speed(entry.sizeBytes, since: started)
                await Self.showFinish(reporter)
                await MainActor.run {
                    self.message = "\(entry.name) is back in \(entry.originalPlace). \(speed)."
                    self.end(.drive)
                }
            } catch {
                await MainActor.run {
                    self.end(.drive)
                    self.show(error, title: "Couldn't Put It Back")
                }
            }
        }
    }

    /// Reads every file on the drive again, to see that they are still right.
    func recheck() {
        guard let drive else { return }
        let reporter = begin()
        Task.detached {
            do {
                let bad = try recheckDrive(drive: drive, progress: reporter)
                if bad.isEmpty { await Self.showFinish(reporter) }
                await MainActor.run {
                    self.damaged = Dictionary(uniqueKeysWithValues: bad.map { ($0.originalPath, $0.files) })
                    self.message = bad.isEmpty ? "Every file on the drive is still fine." : ""
                    self.end(.drive)
                }
            } catch {
                await MainActor.run {
                    self.end(.drive)
                    self.show(error, title: "Couldn't Check the Drive")
                }
            }
        }
    }

    func forget(_ entry: FfiArchiveEntry) {
        guard let drive else { return }
        do {
            try forgetMissing(path: entry.originalPath, drive: drive)
            loadDrive()
        } catch {
            show(error, title: "Couldn't Remove It From the List")
        }
    }

    private func begin() -> ProgressReporter {
        let reporter = ProgressReporter()
        progress = reporter
        message = ""
        tidyPlan = nil
        screen = .moving
        return reporter
    }

    private func end(_ next: Screen) {
        progress = nil
        screen = next
        refreshDrives()
    }

    /// Leaves the last frame up long enough to be read.
    nonisolated private static func showFinish(_ reporter: ProgressReporter) async {
        reporter.finish()
        try? await Task.sleep(for: .seconds(1.9))
    }

    nonisolated private static func speed(_ bytes: UInt64, since started: Date) -> String {
        let seconds = max(Date().timeIntervalSince(started), 0.001)
        return String(format: "%@ in %.1f seconds, %.0f MB a second", formatBytes(bytes), seconds, Double(bytes) / 1_000_000 / seconds)
    }

    // MARK: Problems

    private struct LeftBehind: Error { let names: [String] }

    private func show(_ error: Error, title: String) {
        if let left = error as? LeftBehind {
            let names = left.names.prefix(3).joined(separator: ", ")
            problem = Problem(title: "Copied, but Not Everything Was Deleted", message: "Everything is safely on the drive. These originals couldn't be deleted from your Mac: \(names).")
            queue = []
            screen = .drive
            return
        }
        guard let message = describe(error) else { return }
        problem = Problem(title: title, message: message)
    }

    /// Nil when there is nothing to tell: the person pressed Stop.
    private func describe(_ error: Error) -> String? {
        guard let error = error as? FfiTuckError else { return error.localizedDescription }
        func name(_ path: String) -> String { (path as NSString).lastPathComponent }
        switch error {
        case let .Io(message, path):
            return "Couldn't read or write \(name(path)). \(message)"
        case let .DriveNotConnected(name):
            return "\(name) isn't connected."
        case .NoDriveSpecified, .NoDriveFound:
            return "No external drive was found. Plug one in."
        case .MultipleDrivesFound:
            return "More than one drive is connected. Choose one at the top."
        case let .PathNotFound(path):
            return "\(name(path)) couldn't be found."
        case let .NotArchived(path):
            return "\(name(path)) isn't on this drive."
        case let .AlreadyExists(path):
            return "\(name(path)) already exists."
        case let .InsufficientSpace(_, needed, available):
            return "Not enough space. It needs \(needed) and there is \(available) free."
        case let .ChecksumMismatch(path, _, _):
            return "\(name(path)) didn't match after copying, so nothing was deleted. Check the drive and cable, then try again."
        case let .Manifest(message):
            return "Stash's record on the drive couldn't be read. \(message)"
        case .Cancelled:
            return nil
        case let .Other(message):
            return message
        }
    }
}

extension FfiArchiveEntry: Identifiable {
    public var id: String { originalPath }
    var name: String { (drivePath as NSString).lastPathComponent }
    var originalPlace: String { Places.name(of: (originalPath as NSString).deletingLastPathComponent) }
    var movedAt: Date { Date(timeIntervalSince1970: TimeInterval(archivedAt)) }
    var isAlsoOnMac: Bool { FileManager.default.fileExists(atPath: originalPath) }

    func folder(on drive: FfiDriveInfo) -> String {
        let parent = (drivePath as NSString).deletingLastPathComponent
        let inside = parent.hasPrefix(drive.rootPath) ? String(parent.dropFirst(drive.rootPath.count)) : parent
        // Mirrored paths start with /Users/<name>, which means nothing to people.
        return inside.hasPrefix("/Users/") ? Places.name(of: inside) : Places.joined(inside)
    }
}

/// Short names for folders: "Documents / Uni" instead of a full path.
enum Places {
    static func name(of path: String) -> String {
        let parts = path.split(separator: "/")
        guard parts.first == "Users", parts.count >= 2 else { return joined(path) }
        return parts.count == 2 ? "Home folder" : parts.dropFirst(2).joined(separator: " / ")
    }

    static func joined(_ path: String) -> String {
        let parts = path.split(separator: "/")
        return parts.isEmpty ? "Main folder" : parts.joined(separator: " / ")
    }
}

func formatBytes(_ bytes: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
}
