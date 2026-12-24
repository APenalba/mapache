import SwiftUI

/// What has to be right before the first ride, one thing at a time.
struct WelcomeScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.openURL) private var openURL
    @Environment(\.accessibilityReduceMotion) private var isStill
    @State private var page = Page.location
    let finish: () -> Void

    private enum Page: Int, CaseIterable { case location, bike, hands }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                HStack {
                    Image("Logo")
                        .resizable()
                        .frame(width: 64, height: 64)
                        .clipShape(.rect(cornerRadius: 16, style: .continuous))
                    Spacer()
                    dots
                }
                .accessibilityHidden(true)
                Group {
                    switch page {
                    case .location: location
                    case .bike: bike
                    case .hands: hands
                    }
                }
                .transition(isStill ? .opacity : .push(from: .trailing))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(24)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            buttons.padding(.horizontal, 24).padding(.top, 24).padding(.bottom, 12)
                .background { fade.ignoresSafeArea(edges: .bottom) }
        }
        .background(Self.ground)
        .animation(.snappy, value: page)
    }

    private static let ground = Color(.systemGroupedBackground)

    /// Text that is longer than the screen goes out of sight under the buttons.
    private var fade: some View {
        VStack(spacing: 0) {
            LinearGradient(
                colors: [Self.ground.opacity(0), Self.ground], startPoint: .top, endPoint: .bottom
            )
            .frame(height: 24)
            Self.ground
        }
    }

    private var dots: some View {
        HStack(spacing: 6) {
            ForEach(Page.allCases, id: \.self) { one in
                Capsule()
                    .fill(one == page ? Color.brand : Color(.tertiaryLabel))
                    .frame(width: one == page ? 22 : 8, height: 8)
            }
        }
    }

    private var location: some View {
        card(
            "Mapache needs your location",
            "It draws the map around you while the phone is locked in your pocket. The GPS turns off ten minutes after the motorcycle."
        ) {
            Step(1, "First, tap Allow While Using App")
            Step(2, "Then, tap Change to Always Allow")
            if isHalfway {
                Label(
                    "Always is still missing. Without it the map cannot start with the phone locked.",
                    systemImage: "exclamationmark.triangle.fill"
                )
                .font(.subheadline.weight(.semibold))
            }
        }
    }

    private var bike: some View {
        card(
            "Your motorcycle",
            "The map appears by itself when you switch it on, also with the phone locked."
        ) {
            Step(1, "With the ignition on, pair it in Settings, Bluetooth.")
            Step(2, "Press HOME on the motorcycle to open the map page.")
            Step(3, "Do not swipe Mapache away in the list of open apps: iOS would not start it again.")
            Button("Make sure that it starts, with an automation", systemImage: "arrow.up.forward.app") {
                if let url = URL(string: "shortcuts://create-automation") { openURL(url) }
            }
            .font(.headline)
            .frame(minHeight: 44)
            Text("Bluetooth, your motorcycle, Run Immediately, and the action \"Connect to the dash\".")
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
    }

    private var hands: some View {
        card(
            "Without touching the phone",
            "Once you ride, everything is done by voice or with the buttons of the motorcycle."
        ) {
            tip("mic.fill", "Siri", "\"Take me home with Mapache\"")
            tip(
                "square.grid.2x2.fill", "The menus of the dash",
                "Home, Work and your favourites are in them")
            tip(
                "link", "Links",
                "Copy one from Google Maps, Apple Maps or Waze and Mapache offers to go there")
        }
    }

    private func card(
        _ title: LocalizedStringKey, _ text: LocalizedStringKey, @ViewBuilder content: () -> some View
    ) -> some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 10) {
                Text(title).font(.largeTitle.weight(.bold)).accessibilityAddTraits(.isHeader)
                Text(text).font(.body).foregroundStyle(.primary.opacity(0.75))
            }
            VStack(alignment: .leading, spacing: 10, content: content)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(18)
                .background(
                    Color(.secondarySystemGroupedBackground),
                    in: .rect(cornerRadius: 26, style: .continuous))
        }
    }

    private func tip(
        _ symbol: String, _ title: LocalizedStringKey, _ text: LocalizedStringKey
    ) -> some View {
        HStack(spacing: 14) {
            IconTile(symbol: symbol)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline)
                Text(text).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
    }

    // MARK: Going on

    private var isUnasked: Bool { engine.permission == .notDetermined }

    /// Said yes to the first question only, or no.
    private var isHalfway: Bool { !isUnasked && engine.permission != .authorizedAlways }

    @ViewBuilder private var buttons: some View {
        VStack(spacing: 8) {
            if page == .location, isHalfway {
                Button {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                } label: {
                    Text("Open Settings").panelAction(.brand, .onAccent)
                }
                Button { next() } label: { Text("Not now").panelAction(.quiet, .primary) }
            } else {
                Button { next() } label: {
                    Text(page == .hands ? "Start" : "Continue").panelAction(.brand, .onAccent)
                }
            }
        }
        .buttonStyle(.press)
    }

    private func next() {
        if page == .location, isUnasked { return engine.askPermission() }
        guard let following = Page(rawValue: page.rawValue + 1) else { return finish() }
        page = following
    }
}
