import SwiftUI

/// A small copy of the bike's screen with what the rider has to know or do.
struct DashCard: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dynamicTypeSize) private var typeSize
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 12) {
                // Very large text needs the room.
                if !typeSize.isAccessibilitySize {
                    DashPicture()
                        .frame(width: 136)
                        .clipShape(.rect(cornerRadius: 14, style: .continuous))
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text(message.title)
                        .font(.headline)
                        .foregroundStyle(.white)
                    if let line = message.line {
                        Text(line)
                            .font(.subheadline)
                            .foregroundStyle(.white.opacity(0.75))
                    }
                }
                .multilineTextAlignment(.leading)
                .lineLimit(4)
                .minimumScaleFactor(0.8)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(12)
            .frame(minHeight: 92)
            .background(Color.ink, in: .rect(cornerRadius: 26, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 26, style: .continuous)
                    .strokeBorder(.white.opacity(0.1))
            }
            .shadow(color: .black.opacity(0.25), radius: 10, y: 3)
        }
        .buttonStyle(.press)
        .dynamicTypeSize(...DynamicTypeSize.accessibility3)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the help for the connection")
    }

    private var message: (title: String, line: String?) {
        let dash = DashWords(engine.status.dash, bluetooth: engine.bluetooth)
        guard let trip = engine.status.trip else { return (dash.title, dash.hint) }
        // The turn comes first, but nobody should believe that a dark dash shows it.
        let isShowing = engine.status.dash == .showing
        let line = isShowing ? nil : dash.title
        switch trip.phase {
        case .waitingForPosition:
            return (
                String(localized: "Waiting for the GPS"),
                line ?? String(localized: "Go out under the open sky.")
            )
        case .calculating:
            return (String(localized: "Calculating the route"), line)
        case .failed:
            return (
                String(localized: "No route found"),
                line ?? String(localized: "Mapache keeps trying.")
            )
        case .wrongWay:
            return (
                String(localized: "You are riding away from the route"),
                line ?? String(localized: "Turn round when it is safe.")
            )
        case .arrived:
            return (String(localized: "You have arrived"), line)
        case .onTheWay:
            guard let next = trip.next else {
                return (String(localized: "Follow the road"), line)
            }
            let turn = Self.split(next)
            return (turn.what, line ?? turn.road)
        }
    }

    /// "In 300 m, right onto High Street." The road goes on a line of its own.
    private static func split(_ next: String) -> (what: String, road: String?) {
        let text = next.hasSuffix(".") ? String(next.dropLast()) : next
        let words = [" por ", " hacia ", " onto ", " towards "]
        let found = words.compactMap { text.range(of: $0) }.min { $0.lowerBound < $1.lowerBound }
        guard let found else { return (text, nil) }
        let start = text.index(after: found.lowerBound)
        return (String(text[..<found.lowerBound]), String(text[start...]))
    }
}

/// How the link with the bike is doing, and what to do next.
struct DashWords {
    let title: String
    let hint: String

    init(_ dash: DashState, bluetooth: BluetoothState) {
        switch (dash, bluetooth) {
        case (.absent, .off):
            title = String(localized: "Turn Bluetooth on")
            hint = String(localized: "Without it the phone cannot find the motorcycle.")
        case (.absent, .denied):
            title = String(localized: "Mapache may not use Bluetooth")
            hint = String(localized: "Allow it in the settings of the phone. Tap for help.")
        case (.absent, _):
            title = String(localized: "Switch the motorcycle on")
            hint = String(localized: "The map appears by itself, also with the phone locked.")
        case (.connecting, _):
            title = String(localized: "Connecting to the dash")
            hint = String(localized: "It takes a couple of seconds.")
        case (.waiting, _):
            title = String(localized: "Press HOME on the motorcycle")
            hint = String(localized: "The dash is ready and waits for you to open its map page.")
        case (.showing, _):
            title = String(localized: "The map is on the dash")
            hint = String(localized: "You can lock the phone and put it away.")
        case (.contested, _):
            title = String(localized: "Another app is using the dash")
            hint = String(localized: "Tap to see how to fix it.")
        }
    }
}

/// What the dash shows. Without a motorcycle the raccoon sleeps, unless a preview is wanted.
struct DashPicture: View {
    @Environment(Engine.self) private var engine
    @State private var picture: UIImage?
    var isPreview = false

    var body: some View {
        ZStack {
            Color(red: 0.02, green: 0.035, blue: 0.045)
            if isAwake, let picture {
                Image(uiImage: picture).resizable()
            } else {
                Image("LogoAsleep")
                    .resizable()
                    .scaledToFit()
                    .padding(8)
                    .opacity(0.55)
            }
        }
        .aspectRatio(2, contentMode: .fit)
        .accessibilityElement()
        .accessibilityLabel(
            engine.status.dash == .showing ? "Picture on the dash" : "Preview of the dash")
        .task(id: engine.isVisible && isAwake) {
            guard isAwake else { return picture = nil }
            while engine.isVisible, !Task.isCancelled {
                picture = await engine.preview()
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    private var isAwake: Bool { isPreview || engine.status.dash == .showing }
}
