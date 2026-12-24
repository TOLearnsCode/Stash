import SwiftUI

/// Covers the window while files are copied, checked or put back.
struct MovingView: View {
    let progress: ProgressReporter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.25 : 1.0 / 60)) { context in
            MovingFrame(state: progress.snapshot, now: context.date, still: reduceMotion)
        }
    }
}

/// One moment of the moving screen.
struct MovingFrame: View {
    let state: MovingState
    let now: Date
    var still = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let dark = colorScheme == .dark
        GeometryReader { window in
            let size = window.size
            let scale = max(0.3, min(400 / 480, (size.width - 40) / 480, (size.height - 130) / 452))
            let top = max(0, (size.height - 452 * scale - 118) / 2 - 20 * scale)
            ZStack(alignment: .top) {
                // The canvas covers the window so papers fall from its very top.
                Canvas { context, _ in
                    context.translateBy(x: (size.width - 480 * scale) / 2, y: top)
                    context.scaleBy(x: scale, y: scale)
                    PocketScene(state: state, now: now, still: still, dark: dark, ceiling: -top / scale).draw(in: context)
                }
                .accessibilityHidden(true)

                VStack(spacing: 3) {
                    Text(title)
                        .font(.system(size: 24, weight: .semibold))
                    Text(timeText)
                        .font(.system(size: 15, weight: .medium))
                        .monospacedDigit()
                        .padding(.bottom, 3)
                    if state.stage == .moving || state.stage == .checking {
                        Text(state.file.isEmpty ? " " : state.file)
                            .font(.system(size: 13))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .frame(maxWidth: 420)
                        Text(numbers)
                            .font(.system(size: 13))
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                }
                .padding(.horizontal, 24)
                .padding(.top, top + 452 * scale + 8)
            }
            .frame(width: size.width, height: size.height, alignment: .top)
        }
        .background(dark ? Color(hex: 0x131716) : .white)
        .contentShape(Rectangle())
    }

    private var title: String {
        switch state.stage {
        case .moving: return state.back ? "Putting your files back" : "Copying to your drive"
        case .checking: return "Checking every file"
        case .tidying: return "Tidying up"
        case .done: return state.back ? "All back on your Mac" : "Safely stashed"
        }
    }

    private var timeText: String {
        switch state.stage {
        case .done: return "\(formatBytes(state.total)), every file checked"
        case .tidying: return "Almost there"
        default:
            guard let first = state.timeLeft.first else { return "Working out how long this will take" }
            return first.uppercased() + state.timeLeft.dropFirst()
        }
    }

    private var numbers: String {
        guard state.total > 0 else { return " " }
        let done = min(state.completed, state.total)
        let amount = "\(formatBytes(done)) of \(formatBytes(state.total))"
        let seconds = now.timeIntervalSince(state.phaseSince)
        guard seconds > 1 else { return amount }
        return "\(amount), \(Int(Double(done) / 1_000_000 / seconds)) MB a second"
    }
}

/// The pocket and the papers, on a 480 by 452 grid. Papers start above it.
private struct PocketScene {
    let state: MovingState
    let now: Date
    let still: Bool
    let dark: Bool
    /// The top of the window.
    let ceiling: Double

    private enum Kind { case doc, photo, film, music, code }
    private struct Paper {
        var kind: Kind
        var x, y, tilt, opacity, badge: Double
    }

    private static let kinds: [Kind] = [.photo, .doc, .film, .music, .doc, .code, .photo, .doc, .film, .code, .music, .doc, .photo, .doc]
    private static let offsets: [Double] = [-62, 58, -8, 70, -70, 34, -40, 62, -20, 74, -66, 12, 60, -30]
    private static let tilts: [Double] = [-12, 9, -4, 13, -9, 6, -14, 8, 3, 12, -10, -3, 9, -6]
    private static let gap = 0.47
    private static let fall = 0.82
    /// Papers checked one by one on screen, newest at the front.
    private static let shown = 5

    private var accent: Color { dark ? Color(hex: 0xB9DBD0) : Color(hex: 0x1D3B38) }
    private let tile = Path(roundedRect: CGRect(x: 80, y: 110, width: 320, height: 320), cornerRadius: 72, style: .continuous)

    private func seconds(since date: Date?) -> Double {
        guard let date else { return 0 }
        return max(0, now.timeIntervalSince(date))
    }

    /// When paper `i` lands (or, going back, when it has left).
    private func landing(_ i: Int) -> Double { 0.15 + Double(i) * Self.gap + Self.fall }

    /// Seconds since papers started moving. An item that only needs checking
    /// starts with a full pocket.
    private var clock: Double { state.movingSince == nil ? 1000 : seconds(since: state.movingSince) }

    /// The last paper to set off. Even a tiny file gets a few.
    private var last: Int {
        guard let start = state.movingSince else { return 13 }
        let length = (state.movedAt ?? now).timeIntervalSince(start)
        return max(Self.shown - 1, Int((length - 0.15) / Self.gap))
    }

    private func papers() -> [Paper] { state.back ? papersLeaving() : papersArriving() }

    private func papersArriving() -> [Paper] {
        let t = clock
        let last = self.last
        let newest = min(last, Int((t - 0.15) / Self.gap))
        guard t > 0.15, newest >= 0 else { return [] }
        let tuck = smooth(seconds(since: state.doneAt) / 0.45)
        let checkedPapers = state.checked * Double(Self.shown)
        var result = [Paper]()
        for i in max(0, newest - 9)...newest {
            let age = t - (landing(i) - Self.fall)
            if age <= 0 || (still && age < Self.fall) { continue }
            var depth = 0.0
            if i < newest {
                for j in (i + 1)...newest { depth += smooth((t - landing(j)) / 0.3 + 0.5) }
            }
            if depth > 6.5 { continue }
            var paper = place(i, fallen: clamp(age / Self.fall), rest: 250 + depth * 12 + tuck * 74)
            let settle = age - Self.fall
            if settle > 0, !still { paper.y += 16 * exp(-7 * settle) * sin(17 * settle) }
            paper.opacity = clamp(6.5 - depth)
            let order = last - i  // 0 is the front paper, which is checked last
            if state.stage != .moving, order < Self.shown {
                let part = clamp(checkedPapers - Double(Self.shown - 1 - order))
                paper.badge = pop((part - 0.3) / 0.35)
                if !still { paper.y -= sin(.pi * part) * 46 }
            }
            result.append(paper)
        }
        return result
    }

    private func papersLeaving() -> [Paper] {
        let t = clock
        let last = self.last
        // Once everything is copied, whatever is still drawn sinks out of sight.
        let sink = smooth(seconds(since: state.movedAt) / 0.6) * 220
        let first = max(0, Int((t - 0.15 - Self.fall) / Self.gap))
        var result = [Paper]()
        for i in (first...(first + 9)).reversed() {
            let age = t - (landing(i) - Self.fall)
            let leaving = age > 0 && i <= last
            if leaving, still || age >= Self.fall { continue }
            var depth = 0.0
            if i > first {
                for j in first..<i where j <= last { depth += 1 - smooth((t - landing(j) + Self.fall) / 0.3 + 0.5) }
            }
            if depth > 6.5 { continue }
            var paper = place(i, fallen: leaving ? 1 - clamp(age / Self.fall) : 1, rest: 250 + depth * 12)
            if !leaving { paper.y += sink }
            paper.opacity = clamp(6.5 - depth)
            result.append(paper)
        }
        return result
    }

    private func place(_ i: Int, fallen u: Double, rest: Double) -> Paper {
        let n = i % Self.kinds.count
        let sway = still ? 0 : sin(u * 5 + Double(i)) * 26 * (1 - u)
        let start = min(-120, ceiling - 110)
        let spin: Double = i % 2 == 0 ? -80 : 70
        return Paper(
            kind: Self.kinds[n],
            x: 240 + Self.offsets[n] * (0.35 + 0.65 * u) + sway,
            y: start + (rest - start) * u * u,
            tilt: Self.tilts[n] + (1 - u) * spin,
            opacity: 1,
            badge: 0
        )
    }

    /// How far the pocket's edge gives when papers land or leave.
    private var dip: Double {
        guard !still, state.movingSince != nil else { return 0 }
        let t = clock
        let shift = state.back ? Self.fall : 0
        let newest = min(last, Int((t + shift - 0.15 - Self.fall) / Self.gap))
        guard newest >= 0 else { return 0 }
        var total = 0.0
        for i in max(0, newest - 3)...newest {
            let since = t - landing(i) + shift
            if since > 0, since < 1.2 { total += 13 * exp(-6 * since) * cos(17 * since) }
        }
        return state.back ? -total * 0.7 : total
    }

    func draw(in context: GraphicsContext) {
        drawRing(context)
        let bounds = CGRect(x: 80, y: 110, width: 320, height: 320)
        context.fill(tile, with: .color(Color(hex: 0x16302D)))
        context.fill(tile, with: vertical([Color(hex: 0x2F5D56), Color(hex: 0x122724).opacity(0)], from: 110, to: 430))
        context.fill(tile, with: .radialGradient(
            Gradient(colors: [Color(hex: 0x7FC0B1).opacity(0.45 + 0.17 * state.moved), Color(hex: 0x7FC0B1).opacity(0)]),
            center: CGPoint(x: 240, y: 190), startRadius: 0, endRadius: 224))

        // Papers may start above the tile but never show below or beside it.
        var inside = context
        var opening = Path(CGRect(x: 80, y: ceiling - 300, width: 320, height: 560 - ceiling))
        opening.addPath(tile)
        inside.clip(to: opening)
        for paper in papers() { draw(paper, in: inside) }

        var pocket = context
        pocket.clip(to: tile)
        drawPocket(pocket)
        context.stroke(Path(roundedRect: bounds.insetBy(dx: 2, dy: 2), cornerRadius: 70, style: .continuous), with: .color(.white.opacity(0.16)), lineWidth: 2.5)
    }

    private func drawRing(_ context: GraphicsContext) {
        var ring = Path()
        ring.move(to: CGPoint(x: 240, y: 96))
        ring.addLine(to: CGPoint(x: 328, y: 96))
        ring.addArc(center: CGPoint(x: 328, y: 182), radius: 86, startAngle: .degrees(-90), endAngle: .degrees(0), clockwise: false)
        ring.addArc(center: CGPoint(x: 328, y: 358), radius: 86, startAngle: .degrees(0), endAngle: .degrees(90), clockwise: false)
        ring.addArc(center: CGPoint(x: 152, y: 358), radius: 86, startAngle: .degrees(90), endAngle: .degrees(180), clockwise: false)
        ring.addArc(center: CGPoint(x: 152, y: 182), radius: 86, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        ring.closeSubpath()
        context.stroke(ring, with: .color(dark ? Color(hex: 0x2B3230) : Color(hex: 0xE6E6EA)), lineWidth: 6)
        if state.moved > 0.004 {
            context.stroke(ring.trimmedPath(from: 0, to: state.moved), with: .color(accent), style: StrokeStyle(lineWidth: 6, lineCap: .round))
        }
        let burst = clamp(seconds(since: state.doneAt) / 0.9)
        if state.stage == .done, !still, burst < 1 {
            var pulse = context
            pulse.translateBy(x: 240, y: 270)
            pulse.scaleBy(x: 1 + burst * 0.16, y: 1 + burst * 0.16)
            pulse.translateBy(x: -240, y: -270)
            pulse.stroke(ring, with: .color(accent.opacity((1 - burst) * 0.6)), lineWidth: 3)
        }
    }

    private func edge(_ offset: Double, _ dip: Double) -> Path {
        let side = 288 - dip * 0.25 + offset
        let middle = 320 + dip + offset
        var path = Path()
        path.move(to: CGPoint(x: 80, y: side))
        path.addCurve(to: CGPoint(x: 240, y: middle), control1: CGPoint(x: 158, y: side), control2: CGPoint(x: 170, y: middle))
        path.addCurve(to: CGPoint(x: 400, y: side), control1: CGPoint(x: 310, y: middle), control2: CGPoint(x: 322, y: side))
        return path
    }

    private func drawPocket(_ context: GraphicsContext) {
        let dip = self.dip
        func filled(_ offset: Double) -> Path {
            var path = edge(offset, dip)
            path.addLine(to: CGPoint(x: 400, y: 440))
            path.addLine(to: CGPoint(x: 80, y: 440))
            path.closeSubpath()
            return path
        }
        context.fill(filled(-46), with: vertical([Color(hex: 0x04110F).opacity(0), Color(hex: 0x04110F).opacity(0.55)], from: 240, to: 440))
        context.fill(filled(0), with: vertical([Color(hex: 0x5A988B), Color(hex: 0x3D7166), Color(hex: 0x27504A)], from: 288, to: 440))
        context.stroke(edge(2, dip), with: .color(Color(hex: 0xB8E2D5).opacity(0.8)), lineWidth: 4)

        // The stitching lights up as files are checked.
        let stitch = edge(21, dip)
        context.stroke(stitch, with: .color(Color(hex: 0xCFEADF).opacity(0.32)), style: StrokeStyle(lineWidth: 4, lineCap: .round, dash: [11, 9]))
        if state.checked > 0 {
            var lit = context
            lit.clip(to: Path(CGRect(x: 80, y: 260, width: 320 * state.checked, height: 170)))
            lit.stroke(stitch, with: .color(Color(hex: 0xFFF3D2)), style: StrokeStyle(lineWidth: 5.5, lineCap: .round, dash: [11, 9]))
        }
        let drawn = still && state.stage == .done ? 1 : smooth((seconds(since: state.doneAt) - 0.2) / 0.5)
        if drawn > 0 {
            var tick = Path()
            tick.move(to: CGPoint(x: 208, y: 378))
            tick.addLine(to: CGPoint(x: 231, y: 400))
            tick.addLine(to: CGPoint(x: 274, y: 354))
            context.stroke(tick.trimmedPath(from: 0, to: drawn), with: .color(Color(hex: 0xFFFAF0)), style: StrokeStyle(lineWidth: 13, lineCap: .round, lineJoin: .round))
        }
    }

    private func draw(_ paper: Paper, in context: GraphicsContext) {
        var c = context
        c.translateBy(x: paper.x, y: paper.y)
        c.rotate(by: .degrees(paper.tilt))
        c.opacity = paper.opacity
        let round = StrokeStyle(lineWidth: 7, lineCap: .round, lineJoin: .round)
        func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double, _ r: Double) -> Path {
            Path(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerRadius: r)
        }
        func lines(_ points: [[(Double, Double)]]) -> Path {
            var path = Path()
            for run in points { path.addLines(run.map { CGPoint(x: $0.0, y: $0.1) }) }
            return path
        }
        c.fill(rect(-54, -68, 114, 146, 14), with: .color(Color(hex: 0x04110F).opacity(0.16)))
        let sheet = rect(-57, -73, 114, 146, 12)
        switch paper.kind {
        case .doc:
            c.fill(sheet, with: vertical([Color(hex: 0xFFFDF8), Color(hex: 0xE9E0CF)], from: -73, to: 73))
            c.stroke(lines([[(-38, -22), (38, -22)], [(-38, 0), (38, 0)], [(-38, 22), (20, 22)]]), with: .color(Color(hex: 0xBCCAC3)), style: round)
            c.stroke(lines([[(-38, -46), (8, -46)]]), with: .color(Color(hex: 0x4F897D)), style: round)
        case .photo:
            c.fill(sheet, with: .color(Color(hex: 0xA9D3C5)))
            let picture = rect(-47, -63, 94, 100, 7)
            c.fill(picture, with: .color(Color(hex: 0xE4F1EA)))
            c.fill(Path(ellipseIn: CGRect(x: -34, y: -50, width: 24, height: 24)), with: .color(Color(hex: 0xF2C879)))
            var view = c
            view.clip(to: picture)
            view.fill(lines([[(-47, 26), (-12, -10), (12, 14), (28, -2), (47, 18), (47, 37), (-47, 37)]]), with: .color(Color(hex: 0x4B8578)))
        case .film:
            c.fill(sheet, with: .color(Color(hex: 0x244944)))
            c.stroke(lines([[(-46, -60), (-46, 60)], [(46, -60), (46, 60)]]), with: .color(Color(hex: 0x7FB3A5)), style: StrokeStyle(lineWidth: 9, dash: [10, 9]))
            c.fill(Path(ellipseIn: CGRect(x: -25, y: -47, width: 50, height: 50)), with: .color(Color(hex: 0xD9ECE4)))
            c.fill(lines([[(-8, -35), (14, -22), (-8, -9)]]), with: .color(Color(hex: 0x244944)))
        case .music:
            c.fill(sheet, with: .color(Color(hex: 0xEFD9AE)))
            let ink = GraphicsContext.Shading.color(Color(hex: 0x6B4D17))
            c.stroke(lines([[(-14, 6), (-14, -42), (24, -50), (24, -4)]]), with: ink, style: round)
            c.fill(Path(ellipseIn: CGRect(x: -37, y: -3, width: 26, height: 20)), with: ink)
            c.fill(Path(ellipseIn: CGRect(x: 1, y: -13, width: 26, height: 20)), with: ink)
        case .code:
            c.fill(sheet, with: .color(Color(hex: 0x7FB9AA)))
            c.stroke(lines([[(-16, -46), (-38, -24), (-16, -2)], [(16, -46), (38, -24), (16, -2)]]), with: .color(Color(hex: 0x12302B)), style: round)
        }
        guard paper.badge > 0 else { return }
        c.translateBy(x: 40, y: -56)
        c.scaleBy(x: paper.badge, y: paper.badge)
        let dot = Path(ellipseIn: CGRect(x: -17, y: -17, width: 34, height: 34))
        c.fill(dot, with: .color(Color(hex: 0x1D3B38)))
        c.stroke(dot, with: .color(.white), lineWidth: 3)
        c.stroke(lines([[(-7, 0), (-2, 6), (8, -6)]]), with: .color(.white), style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round))
    }

    private func vertical(_ colors: [Color], from top: Double, to bottom: Double) -> GraphicsContext.Shading {
        .linearGradient(Gradient(colors: colors), startPoint: CGPoint(x: 0, y: top), endPoint: CGPoint(x: 0, y: bottom))
    }
}

private func clamp(_ v: Double) -> Double { min(1, max(0, v)) }

private func smooth(_ v: Double) -> Double {
    let u = clamp(v)
    return u * u * (3 - 2 * u)
}

/// Grows past full size, then settles.
private func pop(_ v: Double) -> Double {
    let u = clamp(v)
    if u == 0 { return 0 }
    let w = u - 1
    return 1 + 2.7 * w * w * w + 1.7 * w * w
}

extension Color {
    init(hex: UInt32) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }
}

/// Draws set moments of the screen to image files and quits, so the build can
/// check it without a person: STASH_RENDER=<folder> Tuck.app/Contents/MacOS/Tuck
enum MovingPreview {
    static func renderIfAsked() {
        guard let folder = ProcessInfo.processInfo.environment["STASH_RENDER"] else { return }
        MainActor.assumeIsolated { render(to: URL(fileURLWithPath: folder)) }
        exit(0)
    }

    @MainActor private static func render(to folder: URL) {
        let start = Date(timeIntervalSinceReferenceDate: 0)
        let total: UInt64 = 15_200_000_000
        func at(_ t: Double) -> Date { start.addingTimeInterval(t) }
        func state(_ stage: MovingState.Stage, back: Bool = false, part: Double, movedAt: Double? = nil, checked: Double = 0, doneAt: Double? = nil) -> MovingState {
            var s = MovingState()
            s.stage = stage
            s.back = back
            s.movingSince = start
            s.phaseSince = start
            s.movedAt = movedAt.map(at)
            s.doneAt = doneAt.map(at)
            s.total = total
            s.completed = UInt64(Double(total) * part)
            s.checked = checked
            s.file = "A very long file name that somebody forgot to shorten before they saved it.mov"
            s.timeLeft = "about 40 sec left"
            return s
        }
        let moments: [(MovingState, Double, ColorScheme)] = [
            (state(.moving, part: 0.05), 0.75, .light),
            (state(.moving, part: 0.4), 20.3, .light),
            (state(.checking, part: 0.5, movedAt: 30, checked: 0.5), 40, .dark),
            (state(.done, part: 1, movedAt: 30, checked: 1, doneAt: 50), 50.5, .light),
            (state(.done, part: 1, movedAt: 0.3, checked: 1, doneAt: 1.2), 3, .dark),
            (state(.moving, back: true, part: 0.3), 12.4, .light),
            (state(.checking, back: true, part: 0.4, movedAt: 30, checked: 0.4), 40, .dark),
            (state(.done, back: true, part: 1, movedAt: 30, checked: 1, doneAt: 50), 53, .light),
        ]
        let sheet = LazyVGrid(columns: Array(repeating: GridItem(.fixed(360), spacing: 0), count: 4), spacing: 0) {
            ForEach(0..<moments.count, id: \.self) { i in
                MovingFrame(state: moments[i].0, now: at(moments[i].1))
                    .frame(width: 360, height: 440)
                    .environment(\.colorScheme, moments[i].2)
            }
        }
        .frame(width: 1440, height: 880)
        let renderer = ImageRenderer(content: sheet)
        guard let image = renderer.cgImage,
              let data = NSBitmapImageRep(cgImage: image).representation(using: .jpeg, properties: [.compressionFactor: 0.7])
        else { exit(1) }
        try? data.write(to: folder.appendingPathComponent("moving.jpg"))
    }
}
