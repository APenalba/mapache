import SwiftUI

struct SettingsScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @AppStorage(VoiceVolume.key) private var voiceVolume = VoiceVolume.loud
    @State private var isTesting = false

    var body: some View {
        @Bindable var engine = engine
        NavigationStack {
            Form {
                Section {
                    Toggle("Spoken directions and alerts", isOn: $engine.options.speak)
                    Picker("Voice volume", selection: $voiceVolume) {
                        Text("Normal").tag(VoiceVolume.normal)
                        Text("Loud").tag(VoiceVolume.loud)
                        Text("Loudest").tag(VoiceVolume.loudest)
                    }
                    Button("Try the sound", systemImage: "speaker.wave.3") { engine.trySound() }
                    Toggle("Waze alerts", isOn: $engine.options.waze)
                }
                Section {
                    Picker("Picture", selection: $engine.options.quality) {
                        Text("Smooth").tag(Quality.smooth)
                        Text("Balanced").tag(Quality.balanced)
                        Text("Sharp").tag(Quality.sharp)
                    }
                    .pickerStyle(.segmented)
                    Picker("Map colours", selection: $engine.options.appearance) {
                        Text("Automatic").tag(Appearance.automatic)
                        Text("Day").tag(Appearance.day)
                        Text("Night").tag(Appearance.night)
                    }
                } header: {
                    Text("On the dash")
                } footer: {
                    Text("Smooth moves the map up to 24 times a second. Sharp makes texts and lines crisper, at about 15 a second. Standing still, the picture is always sharp.")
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
                    Button("Guided test of the dash") { isTesting = true }
                } footer: {
                    Text("It shows what your dash covers of the picture and whether its own view with turns only works.")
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
