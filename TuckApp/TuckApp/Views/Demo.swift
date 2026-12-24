import SwiftUI

/// For the build: STASH_SHOTS=<folder> opens the app with example files, saves
/// a picture of every screen and quits, so changes can be looked at.
enum Demo {
    static var folder: String? { ProcessInfo.processInfo.environment["STASH_SHOTS"] }

    @MainActor static func run(_ model: StashModel) async {
        guard let folder else { return }
        let home = NSHomeDirectory()
        let drive = FfiDriveInfo(name: "My SSD", mountPath: "/", rootPath: "/Volumes/My SSD")
        func item(_ path: String, _ gigabytes: Double, folder: Bool = false, cloud: Bool = false) -> QueueItem {
            QueueItem(path: "\(home)/\(path)", isDirectory: folder, inICloud: cloud, size: UInt64(gigabytes * 1e9))
        }
        func entry(_ original: String, _ place: String, _ gigabytes: Double, files: UInt64 = 1, missing: Bool = false) -> FfiArchiveEntry {
            FfiArchiveEntry(originalPath: "\(home)/\(original)", drivePath: "/Volumes/My SSD/\(place)", missing: missing, isDirectory: files > 1,
                            archivedAt: 0, sizeBytes: UInt64(gigabytes * 1e9), fileCount: files)
        }
        let few = [item("Downloads/Holiday video.mov", 11), item("Documents/Year 1 notes", 4.2, folder: true, cloud: true)]
        let images = (1...6).map { item("Desktop/Login page \($0).png", 0.01) } + (1...3).map { item("Desktop/Poster \($0).png", 0.01) }
        let entries = [
            entry("Documents/Year 1 notes", "Users/me/Documents/Year 1 notes", 4.2, files: 312),
            entry("Documents/Coursework", "Uni/Coursework", 3.8, files: 96), entry("Desktop/old.txt", "Uni/old.txt", 0.1, missing: true),
            entry("Movies/Drone clips", "Videos/Drone clips", 7.5, files: 41),
        ]
        func set(_ screen: StashModel.Screen, _ queue: [QueueItem] = [], _ destination: Destination = .same, keep: Bool = true) {
            model.screen = screen
            model.queue = queue
            model.destination = destination
            model.keepOriginals = keep
            model.drives = [drive]
            model.drive = drive
            model.driveFolders = ["Uni", "Videos"]
            model.entries = entries
            model.pending = nil
            model.problem = nil
        }
        let reporter = ProgressReporter()
        let shots: [(String, () -> Void)] = [
            ("add", { set(.add) }),
            ("queue", { set(.add, few) }),
            ("sort", { set(.add, few + images, .sorted) }),
            ("check", { set(.check, few, keep: false) }),
            ("moving", {
                reporter.startPhase(phase: "Copying to drive", totalBytes: 15_200_000_000)
                reporter.advance(bytes: 6_000_000_000)
                reporter.file(name: "Holiday video.mov")
                reporter.timeLeft(text: "about 40 sec left")
                model.progress = reporter
                set(.moving)
            }),
            ("done", {
                model.finished = ("Moved", "Your Mac now has 24.2 GB free.", "15.2 GB in 48.1 seconds, 316 MB a second")
                set(.done)
            }),
            ("drive", { set(.drive) }),
        ]
        for mode in ["light", "dark"] {
            UserDefaults.standard.set(mode, forKey: "appearance")
            for (name, show) in shots {
                show()
                try? await Task.sleep(for: .seconds(name == "moving" ? 2.6 : 0.9))
                guard let view = NSApp.windows.first(where: \.isVisible)?.contentView,
                      let image = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { exit(1) }
                view.cacheDisplay(in: view.bounds, to: image)
                let data = image.representation(using: .jpeg, properties: [.compressionFactor: 0.7])
                try? data?.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(mode)-\(name).jpg"))
            }
        }
        UserDefaults.standard.removeObject(forKey: "appearance")
        exit(0)
    }
}
