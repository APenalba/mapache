import SwiftUI

enum SettingsPage: String, Hashable {
    case route, voice, alerts, dash, maps, connection, log, about
}

struct SettingsScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @AppStorage(VoiceVolume.key) private var volume = VoiceVolume.loud
    @AppStorage("units") private var units = UnitChoice.automatic
    @State private var path: [SettingsPage]
    @State private var kept: [Region] = []

    /// Opened from a notice, it starts on the screen that solves it.
    init(page: SettingsPage?) {
        _path = State(initialValue: page.map { [$0] } ?? [])
    }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section { header }
                Section {
                    row(.route, "Route", "arrow.triangle.turn.up.right.diamond.fill", route)
                    row(.voice, "Voice", "speaker.wave.2.fill", voice)
                    row(.alerts, "Alerts", "exclamationmark.triangle.fill", alerts)
                    row(.dash, "Dash of the motorcycle", "rectangle.inset.filled", dash)
                }
                Section {
                    row(.maps, "Offline maps", "map.fill", maps)
                    row(
                        .connection, "Connection with the motorcycle",
                        "dot.radiowaves.left.and.right", connection)
                }
                Section {
                    row(.log, "Log", "list.bullet.rectangle", String(localized: "To report a problem"))
                    row(
                        .about, "About", "info.circle",
                        String(localized: "Licences, sources and code"))
                }
            }
            .navigationTitle("Settings")
            .navigationDestination(for: SettingsPage.self) { page in
                Group {
                    switch page {
                    case .route: RouteSettings()
                    case .voice: VoiceSettings()
                    case .alerts: AlertSettings()
                    case .dash: DashSettings()
                    case .maps: MapsScreen()
                    case .connection: ConnectionScreen()
                    case .log: LogScreen()
                    case .about: AboutScreen()
                    }
                }
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { done }
            }
            .toolbar { done }
        }
        .task {
            engine.showRegions()
            kept = await engine.regions().filter { $0.count > 0 && $0.kept == $0.count }
        }
    }

    private var done: some ToolbarContent {
        ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
    }

    private var header: some View {
        NavigationLink(value: SettingsPage.about) {
            HStack(spacing: 14) {
                Image("Logo")
                    .resizable()
                    .frame(width: 56, height: 56)
                    .clipShape(.rect(cornerRadius: 14, style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: "Mapache \(AppFacts.version)")
                        .font(.headline)
                        .lineLimit(1)
                        .minimumScaleFactor(0.5)
                        .foregroundStyle(.white)
                    Text(AppFacts.expiry(engine.signatureEnds) ?? String(localized: "The map of your motorcycle"))
                        .font(.subheadline)
                        .foregroundStyle(.white.opacity(0.75))
                }
            }
            .padding(.vertical, 6)
        }
        .listRowBackground(Color.ink)
        .environment(\.colorScheme, .dark)
    }

    private func row(
        _ page: SettingsPage, _ title: LocalizedStringKey, _ symbol: String, _ detail: String
    ) -> some View {
        NavigationLink(value: page) {
            HStack(spacing: 14) {
                IconTile(symbol: symbol)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline)
                    Text(detail).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .frame(minHeight: 48)
        }
    }

    // MARK: What is chosen now

    private var route: String {
        let options = engine.options
        let avoided = [
            options.avoidTolls ? String(localized: "tolls") : nil,
            options.avoidMotorways ? String(localized: "motorways") : nil,
            options.avoidFerries ? String(localized: "ferries") : nil,
        ].compactMap { $0 }
        let roads =
            avoided.isEmpty
            ? String(localized: "Any road")
            : String(localized: "Without \(avoided.formatted(.list(type: .and)))")
        let unit =
            units.units == .metric ? String(localized: "Kilometres") : String(localized: "Miles")
        return "\(roads) · \(unit)"
    }

    private var voice: String {
        let directions =
            switch engine.options.directions {
            case .all: String(localized: "All directions")
            case .brief: String(localized: "Only the essential")
            case .off: String(localized: "No directions")
            }
        let loudness =
            switch volume {
            case .normal: String(localized: "Normal")
            case .loud: String(localized: "Loud")
            case .loudest: String(localized: "Loudest")
            }
        return "\(directions) · \(loudness)"
    }

    private var alerts: String {
        let options = engine.options
        let kinds = [
            options.alertCameras ? String(localized: "cameras") : nil,
            options.alertPolice ? String(localized: "police") : nil,
            options.alertHazards ? String(localized: "hazards") : nil,
            options.alertJams ? String(localized: "jams") : nil,
        ].compactMap { $0 }
        guard !kinds.isEmpty else { return String(localized: "No alerts") }
        let list = kinds.formatted(.list(type: .and))
        return list.prefix(1).localizedUppercase + list.dropFirst()
    }

    private var dash: String {
        let quality =
            switch engine.options.quality {
            case .smooth: String(localized: "Smooth")
            case .balanced: String(localized: "Balanced")
            case .sharp: String(localized: "Sharp")
            }
        let colours =
            switch engine.options.appearance {
            case .automatic: String(localized: "Automatic colours")
            case .day: String(localized: "Day colours")
            case .night: String(localized: "Night colours")
            }
        return "\(quality) · \(colours)"
    }

    private var maps: String {
        guard !kept.isEmpty else { return String(localized: "They download by themselves") }
        let bytes = kept.reduce(0) { $0 + Int64($1.bytes) }
        return String(
            localized: "Regions: \(kept.count) · \(bytes.formatted(.byteCount(style: .file)))")
    }

    private var connection: String {
        switch engine.status.dash {
        case .absent: String(localized: "Start by itself, and help")
        case .connecting: String(localized: "Connecting to the dash")
        case .waiting: String(localized: "Press HOME on the motorcycle")
        case .showing: String(localized: "Connected")
        case .contested: String(localized: "Another app is using the dash")
        }
    }
}

enum AppFacts {
    static var version: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    }

    static func expiry(_ date: Date?) -> String? {
        guard let date else { return nil }
        let when = date.formatted(.relative(presentation: .named))
        return String(localized: "Expires \(when): renew it in SideStore")
    }
}
