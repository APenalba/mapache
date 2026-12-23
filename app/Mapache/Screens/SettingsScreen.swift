import SwiftUI

struct SettingsScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var isTesting = false

    var body: some View {
        @Bindable var engine = engine
        NavigationStack {
            Form {
                Section {
                    Toggle("Spoken directions and alerts", isOn: $engine.options.speak)
                    Toggle("Waze alerts", isOn: $engine.options.waze)
                    Picker("Map colours", selection: $engine.options.appearance) {
                        Text("Automatic").tag(Appearance.automatic)
                        Text("Day").tag(Appearance.day)
                        Text("Night").tag(Appearance.night)
                    }
                }
                Section {
                    NavigationLink("Maps") { MapsScreen() }
                }
                Section("Avoid") {
                    Toggle("Tolls", isOn: $engine.options.avoidTolls)
                    Toggle("Motorways", isOn: $engine.options.avoidMotorways)
                    Toggle("Ferries", isOn: $engine.options.avoidFerries)
                }
                Section {
                    Button("Open Shortcuts") {
                        if let url = URL(string: "shortcuts://create-automation") { openURL(url) }
                    }
                } header: {
                    Text("Start with the motorcycle")
                } footer: {
                    Text("iOS usually starts Mapache when the motorcycle connects. To make sure, create an automation: Bluetooth, choose the motorcycle, Run Immediately, and the action \"Connect to the dash\" of Mapache.")
                }
                Section {
                    Toggle("Street name", isOn: $engine.options.nativeStreet)
                    Toggle("Speed limit", isOn: $engine.options.nativeLimit)
                    Toggle("Turns", isOn: $engine.hasNativeTurns)
                } header: {
                    Text("Drawn by the dash itself")
                } footer: {
                    Text("Switch off what the dash shows wrong. The guided test sets this for you.")
                }
                Section {
                    Stepper(value: $engine.options.picturesInFlight, in: 1...3) {
                        LabeledContent(
                            "Pictures at a time", value: "\(engine.options.picturesInFlight)")
                    }
                    Button("Guided test of the dash") { isTesting = true }
                } footer: {
                    Text("More pictures at a time move the map more smoothly. If the dash shows a spinner, use fewer.")
                }
                Section { ShareLogButton() }
                Section {
                    Text("Map data © OpenStreetMap contributors")
                    Text("Mapache is a personal project. It is not made, approved or supported by Yamaha, Garmin, Google or Waze.")
                    if let url = URL(string: "https://github.com/APenalba/mapache") {
                        Link("Source code", destination: url)
                    }
                    LabeledContent("Version", value: version)
                } header: {
                    Text("About")
                }
            }
            .environment(\.defaultMinListRowHeight, 60)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { ShareLogButton() }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done", systemImage: "checkmark") { dismiss() }
                }
            }
        }
        .fullScreenCover(isPresented: $isTesting) { TestScreen() }
    }

    private var version: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    }
}
