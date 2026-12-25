import SwiftUI

/// For the build: STASH_SHOTS=<folder> opens the app with example files, saves
/// a picture of every screen and quits, so changes can be looked at.
/// With STASH_TRY=<folder> and STASH_DRIVE=<name> it first moves the files in
/// that folder to that drive and back for real, and fails if anything differs.
enum Demo {
    /// The history has to be asked for before its screen appears.
    @MainActor static var showHistory = false
    static var folder: String? { ProcessInfo.processInfo.environment["STASH_SHOTS"] }

    @MainActor static func run(_ model: StashModel) async {
        guard let folder else { return }
        let environment = ProcessInfo.processInfo.environment
        if let files = environment["STASH_TRY"], let drive = environment["STASH_DRIVE"] {
            await moveForReal(model, files: URL(fileURLWithPath: files), drive: drive)
        }
        let home = NSHomeDirectory()
        let drive = FfiDriveInfo(name: "My SSD", mountPath: "/", rootPath: "/Volumes/My SSD")
        func item(_ path: String, _ gigabytes: Double, folder: Bool = false, cloud: Bool = false) -> QueueItem {
            QueueItem(path: "\(home)/\(path)", isDirectory: folder, inICloud: cloud, size: UInt64(gigabytes * 1e9), toDownload: cloud ? 1_300_000_000 : 0)
        }
        func entry(_ original: String, _ place: String, _ gigabytes: Double, files: UInt64 = 1, missing: Bool = false) -> FfiArchiveEntry {
            FfiArchiveEntry(originalPath: "\(home)/\(original)", drivePath: "/Volumes/My SSD/\(place)", missing: missing, isDirectory: files > 1,
                            archivedAt: 1_798_110_000, sizeBytes: UInt64(gigabytes * 1e9), fileCount: files, leftOut: [])
        }
        let few = [item("Downloads/Holiday video.mov", 11), item("Documents/Year 1 notes", 4.2, folder: true, cloud: true)]
        let images = (1...6).map { item("Desktop/Login page \($0).png", 0.01) } + (1...3).map { item("Desktop/Poster \($0).png", 0.01) }
        let songs = ["Essence.mp3", "Joro.wav", "Ojuelegba.m4a", "Come Closer.mp3", "Smile.flac"].map { item("Music/Wizkid - \($0)", 0.01) }
        var project = item("Documents/Web project", 0.45, folder: true, cloud: true)
        project.toDownload = 380_000_000
        project.rebuildable = [FfiRebuildable(relativePath: "node_modules", name: "node_modules", files: 18_204, sizeBytes: 320_000_000, toDownload: 310_000_000, how: "run npm install")]
        let entries = [
            entry("Documents/Year 1 notes", "Folders/Year 1 notes", 4.2, files: 312),
            entry("Documents/Coursework site", "Projects/Coursework site", 3.8, files: 96), entry("Desktop/old.txt", "Documents/old.txt", 0.1, missing: true),
            entry("Movies/Holiday.mov", "Videos/Holiday.mov", 7.5),
        ]
        func set(_ screen: StashModel.Screen, _ queue: [QueueItem] = [], _ destination: Destination = .sorted, keep: Bool = true) {
            model.screen = screen
            model.queue = queue
            model.destination = destination
            model.keepOriginals = keep
            model.drives = [drive]
            model.drive = drive
            model.driveFolders = ["Uni", "Videos"]
            model.entries = entries
            model.past = [FfiPastEntry(originalPath: "\(home)/Movies/Drone clips", sizeBytes: 5_100_000_000, archivedAt: 1_797_840_000, endedAt: 1_798_021_000, putBack: true)]
            model.checkedAt = Date(timeIntervalSince1970: 1_798_120_000)
            model.freed = 0
            model.tidyPlan = nil
            showHistory = false
            model.pending = nil
            model.problem = nil
        }
        let reporter = ProgressReporter()
        let shots: [(String, () -> Void)] = [
            ("add", { set(.add) }),
            ("drop", {
                set(.add)
                model.isDropping = true
            }),
            ("queue", {
                model.isDropping = false
                set(.add, few) }),
            ("sort", { set(.add, few + images + songs, .sorted) }),
            ("check", { set(.check, few, keep: false) }),
            ("project", {
                set(.check, [project], keep: false)
                model.leaveOutRebuildable = true
            }),
            ("moving", {
                model.leaveOutRebuildable = false
                reporter.startPhase(phase: "Copying to drive", totalBytes: 2_400_000_000)
                reporter.advance(bytes: 1_100_000_000)
                reporter.file(name: "Holiday video.mov", number: 1, total: 1)
                reporter.timeLeft(text: "about 4 sec left")
                model.progress = reporter
                set(.moving)
            }),
            ("done", {
                model.finished = ("Moved", "Your Mac now has 24.2 GB free.", "15.2 GB in 48.1 seconds, 316 MB a second")
                set(.done)
                model.freed = 15_200_000_000
            }),
            ("drive", { set(.drive) }),
            ("away", { set(.add) }),
            ("history", {
                set(.drive)
                showHistory = true
            }),
            ("tidy", {
                set(.drive)
                model.tidyPlan = [("Documents/Coursework site", "Projects"), ("Documents/Year 1 notes", "Folders"), ("Movies/Holiday.mov", "Videos")]
                    .map { FfiTidyMove(originalPath: "\(home)/\($0.0)", folder: $0.1) }
                    + ["Essence.mp3", "Joro.wav", "Smile.flac", "Ginger.mp3", "Mine.mp3"].map { FfiTidyMove(originalPath: "\(home)/Music/Wizkid - \($0)", folder: "Audio/Wizkid") }
            }),
            ("cleanstart", { set(.clean) }),
            ("clean", {
                func found(_ path: String, _ gigabytes: Double, _ note: String = "", days: UInt64 = 0, bin: Bool = true, name: String? = nil) -> FfiFound {
                    FfiFound(path: "\(home)/\(path)", name: name, sizeBytes: UInt64(gigabytes * 1e9), idleDays: days, note: note, canBin: bin)
                }
                model.cleaner.found = FfiScan(
                    old: [found("Movies/Drone clips", 7.5, days: 420), found("Documents/Year 1 notes", 4.2, days: 250)],
                    rebuildable: [
                        found("Library/Developer/Xcode/DerivedData", 6.1, "Xcode build files. Quit Xcode first"),
                        found("Documents/Web project/node_modules", 0.3, "Run npm install to get it back"),
                    ],
                    choose: [
                        found(".ollama/models/manifests/library/llama3.2/3b", 2, "AI model for Ollama. You can download it again, unless you made it yourself", name: "llama3.2:3b"),
                        found(".t3/worktrees/site/fix-login", 1.4, "Project copy made for an AI agent. Everything in it is saved in git", name: "site / fix-login"),
                        found(".t3/worktrees/site/new-menu", 1.3, "Has changes that aren't saved in git", bin: false, name: "site / new-menu"),
                    ],
                    leftover: [found(".oldtool", 1.9, "Hidden folder of a tool you haven't used in months. May hold logins")],
                    check: [found("Library/Developer/CoreSimulator", 14.8, "iPhone simulators. Remove unused ones in Xcode", bin: false)],
                    duplicates: [FfiDuplicates(sizeBytes: 1_100_000_000, paths: ["\(home)/Downloads/Lecture.mov", "\(home)/Desktop/Lecture.mov"])],
                    unreadable: 0)
                model.cleaner.ticked = ["\(home)/Movies/Drone clips", "\(home)/Downloads/Lecture.mov"]
                model.cleaner.tab = .delete
                set(.clean)
            }),
            ("cleanmove", { model.cleaner.tab = .move }),
            ("cleanleave", { model.cleaner.tab = .leave }),
        ]
        for mode in ["light", "dark"] {
            UserDefaults.standard.set(mode, forKey: "appearance")
            for (name, show) in shots {
                show()
                try? await Task.sleep(for: .seconds(name == "moving" ? 2.6 : 0.9))
                guard let view = NSApp.windows.first(where: \.isVisible)?.contentView,
                      // Twice the size, so the pictures stay sharp in the README.
                      let image = NSBitmapImageRep(
                        bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width) * 2, pixelsHigh: Int(view.bounds.height) * 2,
                        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { exit(1) }
                image.size = view.bounds.size
                view.cacheDisplay(in: view.bounds, to: image)
                let data = image.representation(using: .jpeg, properties: [.compressionFactor: 0.85])
                try? data?.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(mode)-\(name).jpg"))
            }
        }
        UserDefaults.standard.removeObject(forKey: "appearance")
        exit(0)
    }

    @MainActor private static func moveForReal(_ model: StashModel, files: URL, drive: String) async {
        func check(_ ok: Bool, _ what: String) {
            print("TRY \(ok ? "ok" : "FAILED"): \(what) \(model.problem?.message ?? "")")
            if !ok { exit(1) }
        }
        func wait(for screen: StashModel.Screen) async {
            for _ in 0..<600 where model.screen != screen { try? await Task.sleep(for: .milliseconds(100)) }
        }
        func contents() -> [String: Data] {
            let urls = (try? FileManager.default.contentsOfDirectory(at: files, includingPropertiesForKeys: nil)) ?? []
            return Dictionary(uniqueKeysWithValues: urls.map { ($0.lastPathComponent, (try? Data(contentsOf: $0)) ?? Data()) })
        }
        func send(keep: Bool, to destination: Destination = .sorted) async {
            model.add(before.keys.sorted().map { files.appendingPathComponent($0) })
            for _ in 0..<100 where model.queue.contains(where: { $0.size == nil }) { try? await Task.sleep(for: .milliseconds(50)) }
            model.destination = destination
            model.keepOriginals = keep
            model.start()
        }
        let before = contents()
        model.refreshDrives()
        model.choose(model.drives.first { $0.name == drive })
        check(model.drive != nil && before.count > 6, "found the drive and \(before.count) files")

        await send(keep: false)
        try? await Task.sleep(for: .milliseconds(150))
        model.progress?.cancel()
        await wait(for: .check)
        check(model.screen == .check && model.problem == nil && model.entries.isEmpty && contents() == before, "Stop leaves everything as it was")

        await send(keep: true, to: .same)
        await wait(for: .done)
        check(model.entries.count == before.count && contents() == before, "copy keeps the originals")

        await send(keep: false)
        await wait(for: .done)
        check(contents().isEmpty, "move deletes the originals")
        for _ in 0..<150 where model.freed < 300_000_000 { try? await Task.sleep(for: .milliseconds(100)) }
        check(model.freed > 300_000_000, "it measured \(formatBytes(model.freed)) freed")
        model.screen = .drive
        model.planTidying()
        check(model.tidyPlan?.count == before.count, "it plans to tidy everything")
        model.tidy()
        for _ in 0..<100 where model.isTidying { try? await Task.sleep(for: .milliseconds(100)) }
        check(model.problem == nil && model.entries.count == before.count && !model.entries.contains(where: \.missing), "tidying keeps every file")
        model.screen = .done
        let places = Set(model.entries.map { $0.folder(on: model.drive!) })
        check(places == ["Images / Login page", "Other"], "sorted into \(places.sorted())")

        model.recheck()
        await wait(for: .drive)
        check(model.checkedAt != nil && model.damaged.isEmpty && model.problem == nil, "the recheck finds nothing wrong")
        let victim = URL(fileURLWithPath: model.entries.first { $0.name.hasSuffix("png") }!.drivePath)
        let good = try? Data(contentsOf: victim)
        try? Data(count: good?.count ?? 0).write(to: victim)
        model.recheck()
        await wait(for: .moving)
        await wait(for: .drive)
        check(model.damaged.count == 1 && model.checkedAt == nil, "the recheck finds a damaged file")
        try? good?.write(to: victim)
        model.damaged = [:]
        model.screen = .done

        for entry in model.entries {
            model.putBack(entry)
            await wait(for: .drive)
        }
        check(model.entries.isEmpty && model.past.count == before.count && contents() == before, "everything came back the same")
        model.message = ""

        let folder = files.deletingLastPathComponent().appendingPathComponent("stash-scan")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let copies = ["one.bin", "two.bin"].map { folder.appendingPathComponent($0).path }
        let data = Data((0..<60_000_000).map { UInt8(truncatingIfNeeded: $0 &* 31) })
        for copy in copies { FileManager.default.createFile(atPath: copy, contents: data) }
        let cleaner = model.cleaner
        cleaner.scan(root: folder.path)
        for _ in 0..<600 where cleaner.progress != nil { try? await Task.sleep(for: .milliseconds(100)) }
        check(cleaner.found?.duplicates.map(\.paths) == [copies], "the scan finds the duplicate")
        cleaner.ticked = Set(copies)
        cleaner.moveToBin()
        check(cleaner.problem != nil && !cleaner.isBinning, "it won't bin every copy")
        cleaner.problem = nil
        cleaner.ticked = [copies[1]]
        cleaner.moveToBin()
        for _ in 0..<100 where cleaner.isBinning { try? await Task.sleep(for: .milliseconds(100)) }
        check(FileManager.default.fileExists(atPath: copies[0]) && !FileManager.default.fileExists(atPath: copies[1]) && cleaner.problem == nil, "one copy goes to the Bin and one stays")
        cleaner.found = nil
        cleaner.message = ""
    }
}
