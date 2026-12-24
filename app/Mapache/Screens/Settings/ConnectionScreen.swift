import SwiftUI

/// Everything the map needs to appear by itself, with what the app can check already checked.
struct ConnectionScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.openURL) private var openURL

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 4) {
                    let words = DashWords(engine.status.dash, bluetooth: engine.bluetooth)
                    Text(words.title).font(.headline).foregroundStyle(.white)
                    Text(engine.status.dash == .contested ? otherApp : words.hint)
                        .font(.subheadline).foregroundStyle(.white.opacity(0.75))
                }
                .padding(.vertical, 6)
                .listRowBackground(Color.ink)
            }
            Section("What it needs") {
                location
                bluetooth
                bike
                automation
                if !engine.refreshesInBackground { refresh }
                Check(
                    state: engine.status.dash == .contested ? .wrong : .unknown,
                    title: "No other app on the dash", detail: otherApp)
                Check(
                    state: engine.status.dash == .showing
                        ? .right : engine.status.dash == .waiting ? .wrong : .unknown,
                    title: "The map page is open",
                    detail: String(localized: "Press HOME on the motorcycle to open it."))
            }
            Section {
                Text("If you swipe Mapache up in the list of open apps, iOS does not start it again when the motorcycle connects. Leave it there: it uses no battery while the motorcycle is off.")
            } header: {
                Text("Do not close the app")
            }
            Section {
                Step(1, "In Shortcuts, Automation, create one of the kind Bluetooth.")
                Step(2, "Choose the motorcycle, Is Connected and Run Immediately.")
                Step(3, "Add the action \"Connect to the dash\" of Mapache.")
                Button("Open Shortcuts", systemImage: "arrow.up.forward.app") {
                    if let url = URL(string: "shortcuts://create-automation") { openURL(url) }
                }
            } header: {
                Text("Make sure that it starts")
            } footer: {
                Text("iOS usually starts Mapache when the motorcycle connects, but it may close it to make room for other apps. This automation covers that case.")
            }
        }
        .settingsRows()
        .navigationTitle("Connection with the motorcycle")
    }

    private var otherApp: String {
        String(localized: "Close StreetCross, Pillion and Y-Connect. If it stays like this, switch the motorcycle off and on.")
    }

    @ViewBuilder private var location: some View {
        let isAlways = engine.permission == .authorizedAlways
        let isRight = isAlways && engine.seesWholePosition
        Check(
            state: isRight ? .right : .wrong, title: "Location always and precise",
            detail: isRight
                ? String(localized: "The map can start with the phone locked.")
                : String(localized: "Set Location to Always and turn on Precise Location")
        ) {
            if !isRight { settingsButton }
        }
    }

    @ViewBuilder private var bluetooth: some View {
        switch engine.bluetooth {
        case .on: Check(state: .right, title: "Bluetooth on")
        case .unknown:
            Check(
                state: .unknown, title: "Bluetooth on",
                detail: String(localized: "Mapache cannot check it now."))
        case .off:
            Check(
                state: .wrong, title: "Bluetooth is off",
                detail: String(localized: "Turn it on in Control Centre."))
        case .denied:
            Check(
                state: .wrong, title: "Mapache may not use Bluetooth",
                detail: String(localized: "Turn on Bluetooth for Mapache in the settings.")
            ) { settingsButton }
        }
    }

    @ViewBuilder private var bike: some View {
        if engine.status.dash != .absent {
            Check(state: .right, title: "Motorcycle connected")
        } else if let seen = engine.bikeSeen {
            let when = seen.formatted(.relative(presentation: .named))
            Check(
                state: .right, title: "Motorcycle paired",
                detail: String(localized: "Last seen \(when)."))
        } else {
            Check(
                state: .unknown, title: "Motorcycle paired",
                detail: String(localized: "Mapache has not seen it yet. With the ignition on, pair it in Settings, Bluetooth. If it is paired with another phone, turn that one's Bluetooth off.")
            ) {
                Button("Pair the motorcycle") { engine.pairBike() }
            }
        }
    }

    @ViewBuilder private var automation: some View {
        if let ran = engine.shortcutRan {
            let when = ran.formatted(.relative(presentation: .named))
            Check(
                state: .right, title: "Automation of Shortcuts",
                detail: String(localized: "It last ran \(when)."))
        } else {
            Check(
                state: .unknown, title: "Automation of Shortcuts",
                detail: String(localized: "It has not run yet. Below are the steps to create it."))
        }
    }

    private var refresh: some View {
        Check(
            state: .wrong, title: "Background App Refresh is off",
            detail: engine.isLowPower
                ? String(localized: "Low Power Mode turns it off. iOS may not start Mapache by itself.")
                : String(localized: "Without it iOS may not start Mapache by itself.")
        ) {
            if !engine.isLowPower { settingsButton }
        }
    }

    private var settingsButton: some View {
        Button("Open Settings") {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        }
    }
}

private struct Check<Action: View>: View {
    enum State { case right, wrong, unknown }

    let state: State
    let title: LocalizedStringKey
    var detail: String?
    @ViewBuilder var action: Action

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Image(systemName: look.symbol)
                .font(.title3)
                .foregroundStyle(look.colour)
                .accessibilityLabel(look.name)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                if let detail { Text(detail).font(.subheadline).foregroundStyle(.secondary) }
                action.font(.headline).buttonStyle(.borderless).padding(.top, 4)
            }
        }
        .padding(.vertical, 6)
    }

    private var look: (symbol: String, colour: Color, name: LocalizedStringKey) {
        switch state {
        case .right: ("checkmark.circle.fill", .accentColor, "Right")
        case .wrong: ("exclamationmark.triangle.fill", .orange, "To fix")
        case .unknown: ("circle.dotted", .secondary, "Not checked")
        }
    }
}

extension Check where Action == EmptyView {
    init(state: State, title: LocalizedStringKey, detail: String? = nil) {
        self.init(state: state, title: title, detail: detail) { EmptyView() }
    }
}
