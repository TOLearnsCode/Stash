import SwiftUI

extension Color {
    init(hex: UInt32) {
        self.init(nsColor: NSColor(hex: hex))
    }

    private init(light: UInt32, dark: UInt32) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            NSColor(hex: appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light)
        })
    }

    static let page = Color(light: 0xFFFFFF, dark: 0x131716)
    static let ink = Color(light: 0x1D1D1F, dark: 0xF1F3F1)
    static let quiet = Color(light: 0x66666B, dark: 0xA6AFAB)
    static let soft = Color(light: 0xF3F3F5, dark: 0x212725)
    static let tab = Color(light: 0xFFFFFF, dark: 0x37413E)
    static let panel = Color(light: 0xF7F7F9, dark: 0x1B201F)
    static let selected = Color(light: 0xEFF4F2, dark: 0x1F2E2A)
    static let hairline = Color(light: 0xE6E6EA, dark: 0x2B3230)
    static let edge = Color(light: 0xD0D0D6, dark: 0x46504D)
    static let pine = Color(light: 0x1D3B38, dark: 0xB9DBD0)
    static let onPine = Color(light: 0xFFFFFF, dark: 0x12211E)
    static let warning = Color(light: 0x8A4B00, dark: 0xF0B869)
}

private extension NSColor {
    convenience init(hex: UInt32) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}

/// The one main action on a screen.
struct MainButtonStyle: ButtonStyle {
    var wide = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 15, weight: .medium))
            .foregroundStyle(Color.onPine)
            .padding(.horizontal, 28)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: 48)
            .background(Color.pine, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .opacity(!isEnabled ? 0.4 : configuration.isPressed ? 0.8 : 1)
            .contentShape(Rectangle())
    }
}

struct QuietButtonStyle: ButtonStyle {
    var height = 48.0
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: height > 40 ? 15 : 13, weight: .medium))
            .foregroundStyle(Color.ink)
            .padding(.horizontal, height > 40 ? 24 : 14)
            .frame(minHeight: height)
            .background(Color.soft, in: RoundedRectangle(cornerRadius: height > 40 ? 14 : 10, style: .continuous))
            .opacity(!isEnabled ? 0.5 : configuration.isPressed ? 0.7 : 1)
            .contentShape(Rectangle())
    }
}

extension ButtonStyle where Self == QuietButtonStyle {
    static var quiet: QuietButtonStyle { QuietButtonStyle() }
    static var smallQuiet: QuietButtonStyle { QuietButtonStyle(height: 32) }
}

/// A round button that holds one symbol.
struct RoundButton: View {
    let symbol: String
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(Color.ink)
                .frame(width: 38, height: 38)
                .background(Color.soft, in: Circle())
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .help(label)
    }
}

/// The column every screen sits in: scrolls if it must, with the main action
/// always in view.
struct Page<Content: View, Footer: View>: View {
    @ViewBuilder var content: Content
    @ViewBuilder var footer: Footer

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                content
                    .frame(maxWidth: 520, alignment: .leading)
                    .padding(.horizontal, 28)
                    .padding(.top, 24)
                    .padding(.bottom, 16)
                    .frame(maxWidth: .infinity)
            }
            footer
                .frame(maxWidth: 520)
                .padding(.horizontal, 28)
                .padding(.top, 10)
                .padding(.bottom, 26)
        }
    }
}

struct Heading: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.system(size: 24, weight: .semibold))
            .foregroundStyle(Color.ink)
            .accessibilityAddTraits(.isHeader)
    }
}
