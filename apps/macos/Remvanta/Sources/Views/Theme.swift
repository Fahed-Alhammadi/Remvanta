import SwiftUI

/// The brand's colours. Everything else uses the system's semantic colours, so light and
/// dark mode, increased contrast and accent settings work as people expect.
enum Brand {
    /// The graphite of the Remvanta mark.
    static let graphite = Color(red: 0x17 / 255, green: 0x1B / 255, blue: 0x22 / 255)
    static let graphiteRaised = Color(red: 0x2A / 255, green: 0x31 / 255, blue: 0x3C / 255)
    /// The mark's grey, used as the light accent on the dark panel.
    static let silver = Color(red: 0x9C / 255, green: 0xA3 / 255, blue: 0xAF / 255)
}

/// A status in words with a small shape beside it: never colour alone.
struct StatusLabel: View {
    enum Kind { case good, waiting, bad, off }
    let text: String
    let kind: Kind

    var body: some View {
        Label {
            Text(text)
        } icon: {
            Image(systemName: symbol).foregroundStyle(color)
        }
        .labelStyle(.titleAndIcon)
        .font(.callout)
        .foregroundStyle(.secondary)
    }

    private var symbol: String {
        switch kind {
        case .good: "checkmark.circle.fill"
        case .waiting: "clock.fill"
        case .bad: "exclamationmark.triangle.fill"
        case .off: "circle"
        }
    }

    private var color: Color {
        switch kind {
        case .good: .green
        case .waiting: .orange
        case .bad: .red
        case .off: .secondary
        }
    }
}

/// A row symbol on a coloured rounded tile, as in System Settings.
struct TileIcon: View {
    let symbol: String
    let color: Color

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 13, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: 26, height: 26)
            .background(color, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// The message shown when something went wrong, with a way to dismiss it.
struct ErrorBanner: View {
    @Bindable var model: AppModel

    var body: some View {
        if let error = model.error, error.sessionID == nil {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red).accessibilityHidden(true)
                Text(error.message).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 12)
                Button("Dismiss") { model.error = nil }.buttonStyle(.link)
            }
            .padding(12)
            .background(.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .accessibilityElement(children: .combine)
        }
    }
}
