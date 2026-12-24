import Foundation
import SwiftUI

@Observable
class TuckService {
    var drives: [FfiDriveInfo] = []
    var selectedDrive: FfiDriveInfo?
    var entries: [FfiArchiveEntry] = []
    var isLoading = false
    var error: AppError?
    var currentProgress: ProgressReporter?
    var pendingOperation: FfiPendingOperation?
    /// How the last move or restore went, shown under the window title.
    var lastResult = ""

    struct AppError: Identifiable {
        let id = UUID()
        let title: String
        let message: String
    }

    func refreshDrives() {
        do {
            drives = try listDrives()
            // Auto-select if only one drive, or keep current selection
            if let current = selectedDrive,
               drives.contains(where: { $0.name == current.name }) {
                // Keep current selection
            } else if drives.count == 1 {
                selectedDrive = drives.first
            } else {
                selectedDrive = nil
            }
            if selectedDrive != nil {
                loadEntries()
            } else {
                entries = []
            }
        } catch {
            self.error = AppError(title: "Drive Error", message: describeError(error))
        }
    }

    func loadEntries() {
        guard let drive = selectedDrive else {
            entries = []
            pendingOperation = nil
            return
        }
        do {
            pendingOperation = try loadPending(driveRoot: drive.rootPath)
            entries = try loadManifestEntries(driveRoot: drive.rootPath)
        } catch {
            self.error = AppError(title: "Load Error", message: describeError(error))
        }
    }

    func resolvePending() {
        guard let drive = selectedDrive else { return }
        do {
            try cleanupPending(driveRoot: drive.rootPath)
            pendingOperation = nil
            loadEntries()
        } catch {
            self.error = AppError(title: "Cleanup Error", message: describeError(error))
        }
    }

    /// Adds one item after another. Two at once would overwrite each other's
    /// records on the drive. Stops at the first problem.
    func addFiles(at paths: [String], keepOriginals: Bool) async {
        for (index, path) in paths.enumerated() {
            let isLast = index == paths.count - 1
            guard await addFile(at: path, keepOriginal: keepOriginals, isLast: isLast) else { return }
        }
    }

    private func addFile(at path: String, keepOriginal: Bool, isLast: Bool) async -> Bool {
        guard let drive = selectedDrive else {
            error = AppError(title: "No Drive", message: "Please connect and select a drive first.")
            return false
        }

        let plan: FfiAddPlan
        do {
            plan = try planAdd(path: path, drive: drive, force: false)
        } catch FfiTuckError.AlreadyExists {
            return await finishEarlierCopy(of: path, on: drive, keepOriginal: keepOriginal, isLast: isLast)
        } catch {
            await MainActor.run {
                self.error = AppError(title: "Add Error", message: describeError(error))
            }
            return false
        }

        let progress = ProgressReporter()
        await MainActor.run {
            self.currentProgress = progress
            self.isLoading = true
        }

        do {
            let started = Date()
            let _ = try executeAdd(plan: plan, progress: progress)
            let result = describeSpeed(bytes: plan.sizeBytes, since: started)
            if !keepOriginal {
                try deleteLocal(path: plan.originalPath)
            }
            if isLast { await showFinish(progress) }
            await MainActor.run {
                self.lastResult = result
                self.currentProgress = nil
                self.isLoading = false
                self.loadEntries()
            }
            return true
        } catch {
            await MainActor.run {
                self.currentProgress = nil
                self.isLoading = false
                self.error = AppError(title: "Add Failed", message: describeError(error))
            }
            return false
        }
    }

    /// The item was copied before with its original kept. If both copies are
    /// still identical, only the delete is left to do.
    private func finishEarlierCopy(of path: String, on drive: FfiDriveInfo, keepOriginal: Bool, isLast: Bool) async -> Bool {
        let name = (path as NSString).lastPathComponent
        let progress = ProgressReporter()
        await MainActor.run {
            self.currentProgress = progress
            self.isLoading = true
        }
        var problem: AppError?
        do {
            if try matchesArchive(path: path, drive: drive, progress: progress) {
                if !keepOriginal {
                    try deleteLocal(path: path)
                }
                if isLast { await showFinish(progress) }
            } else {
                problem = AppError(
                    title: "Already on Your Drive",
                    message: "A different version of \(name) is already on the drive. Nothing was changed. Rename yours to keep both."
                )
            }
        } catch {
            problem = AppError(title: "Add Failed", message: describeError(error))
        }
        let failure = problem
        await MainActor.run {
            self.currentProgress = nil
            self.isLoading = false
            self.error = failure
            if failure == nil {
                self.lastResult = keepOriginal
                    ? "\(name) was already on the drive, and it matches"
                    : "\(name) was already on the drive. It matched, so the original was deleted"
            }
            self.loadEntries()
        }
        return failure == nil
    }

    func restoreEntry(_ entry: FfiArchiveEntry, keepArchive: Bool) async {
        guard let drive = selectedDrive else { return }

        let plan: FfiRestorePlan
        do {
            plan = try planRestore(path: entry.originalPath, drive: drive)
        } catch {
            await MainActor.run {
                self.error = AppError(title: "Restore Error", message: describeError(error))
            }
            return
        }

        let progress = ProgressReporter()
        await MainActor.run {
            self.currentProgress = progress
            self.isLoading = true
        }

        do {
            let started = Date()
            try executeRestore(plan: plan, keepArchive: keepArchive, progress: progress)
            let result = describeSpeed(bytes: entry.sizeBytes, since: started)
            await showFinish(progress)
            await MainActor.run {
                self.lastResult = result
                self.currentProgress = nil
                self.isLoading = false
                self.loadEntries()
            }
        } catch {
            await MainActor.run {
                self.currentProgress = nil
                self.isLoading = false
                self.error = AppError(title: "Restore Failed", message: describeError(error))
            }
        }
    }

    /// Leaves the last frame up long enough to be read.
    private func showFinish(_ progress: ProgressReporter) async {
        progress.finish()
        try? await Task.sleep(for: .seconds(1.9))
    }

    private func describeSpeed(bytes: UInt64, since started: Date) -> String {
        let seconds = max(Date().timeIntervalSince(started), 0.001)
        let speed = Double(bytes) / 1_000_000 / seconds
        return String(format: "%@ in %.1f seconds (%.0f MB per second)", formatBytes(bytes), seconds, speed)
    }

    private func describeError(_ error: Error) -> String {
        guard let error = error as? FfiTuckError else { return error.localizedDescription }
        func name(_ path: String) -> String { (path as NSString).lastPathComponent }
        switch error {
        case let .Io(message, path):
            return "Couldn't read or write \(name(path)). \(message)"
        case let .DriveNotConnected(name):
            return "\(name) isn't connected."
        case .NoDriveSpecified, .NoDriveFound:
            return "No external drive was found. Plug one in and press refresh."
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
            return "Cancelled."
        case let .Other(message):
            return message
        }
    }
}
