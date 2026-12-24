import Foundation

/// What the moving screen needs to draw one frame.
struct MovingState {
    enum Stage { case moving, checking, tidying, done }

    var stage = Stage.moving
    /// True when files are going back to the Mac.
    var back = false
    /// When papers started and stopped going in (or out) of the pocket.
    var movingSince: Date?
    var movedAt: Date?
    var doneAt: Date?
    var phase = ""
    var phaseSince = Date()
    var completed: UInt64 = 0
    var total: UInt64 = 0
    /// 0 to 1: how much has been checked, across every checking phase.
    var checked = 0.0
    var file = ""
    var fileNumber: UInt64 = 0
    var fileCount: UInt64 = 0
    var timeLeft = ""

    var moved: Double {
        if stage != .moving { return 1 }
        return total > 0 ? min(1, Double(completed) / Double(total)) : 0
    }
}

final class ProgressReporter: FfiProgress, @unchecked Sendable {
    private let lock = NSLock()
    private var state = MovingState()
    private var stopping = false
    /// Set before the copy starts.
    var downloads: CloudDownloads?

    var snapshot: MovingState {
        lock.lock()
        defer { lock.unlock() }
        return state
    }

    private func change(_ update: (inout MovingState) -> Void) {
        lock.lock()
        update(&state)
        lock.unlock()
    }

    func startPhase(phase: String, totalBytes: UInt64) {
        change { s in
            let now = Date()
            s.phase = phase
            s.phaseSince = now
            // A phase without a size (tidying up) keeps the last total, which
            // is what the finished screen shows.
            if totalBytes > 0 {
                s.total = totalBytes
                s.completed = 0
            }
            s.timeLeft = ""
            s.fileCount = 0
            switch phase {
            case "Copying to drive", "Restoring files":
                s.stage = .moving
                s.back = phase == "Restoring files"
                s.movingSince = now
                s.movedAt = nil
                s.checked = 0
            case "Removing archive copy":
                s.stage = .tidying
                s.checked = 1
            default:
                s.stage = .checking
                if s.movedAt == nil { s.movedAt = now }
            }
        }
    }

    func advance(bytes: UInt64) {
        change { s in
            s.completed += bytes
            guard s.stage == .checking, s.total > 0 else { return }
            let part = min(1, Double(s.completed) / Double(s.total))
            // An item already on the drive has both copies checked in turn.
            switch s.phase {
            case "Checking the original": s.checked = part / 2
            case "Checking the copy": s.checked = 0.5 + part / 2
            default: s.checked = part
            }
        }
    }

    func file(name: String, number: UInt64, total: UInt64) {
        change { s in
            s.file = name
            s.fileNumber = number
            s.fileCount = total
        }
    }

    func timeLeft(text: String) {
        change { $0.timeLeft = text }
    }

    func finishPhase() {}

    func copied(path: String) {
        downloads?.copied(path)
    }

    func isCancelled() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return stopping
    }

    func cancel() {
        lock.lock()
        stopping = true
        lock.unlock()
    }

    /// Copied and checked: only deleting the originals is left.
    func tidy() {
        change { s in
            s.stage = .tidying
            s.checked = 1
        }
    }

    /// Everything went well: show the finished screen.
    func finish() {
        change { s in
            s.stage = .done
            s.checked = 1
            s.doneAt = Date()
        }
    }
}
