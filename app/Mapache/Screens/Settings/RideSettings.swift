import SwiftUI

struct RouteSettings: View {
    @Environment(Engine.self) private var engine
    @AppStorage("units") private var units = UnitChoice.automatic

    var body: some View {
        @Bindable var engine = engine
        Form {
            Section {
                Toggle("Tolls", isOn: $engine.options.avoidTolls)
                Toggle("Motorways", isOn: $engine.options.avoidMotorways)
                Toggle("Ferries", isOn: $engine.options.avoidFerries)
            } header: {
                Text("Avoid")
            } footer: {
                Text("If there is no other way, the route uses them all the same.")
            }
            Section {
                Picker("Change by itself", selection: $engine.options.changeRouteFromMin) {
                    Text("Never").tag(UInt8?.none)
                    Text("From 3 min").tag(UInt8?.some(3))
                    Text("From 10 min").tag(UInt8?.some(10))
                }
            } header: {
                Text("When another way is quicker")
            } footer: {
                Text("It changes by itself when the traffic makes another way this much quicker. A route you chose by hand stays.")
            }
            Section {
                Picker("Units", selection: $units) {
                    Text("Those of the phone").tag(UnitChoice.automatic)
                    Text("Kilometres").tag(UnitChoice.metric)
                    Text("Miles").tag(UnitChoice.miles)
                }
            } footer: {
                Text("On the dash, on the phone and in the voice.")
            }
        }
        .settingsRows()
        .navigationTitle("Route")
        .onChange(of: units) { engine.options.units = units.units }
    }
}

struct VoiceSettings: View {
    @Environment(Engine.self) private var engine
    @AppStorage(VoiceVolume.key) private var volume = VoiceVolume.loud
    @AppStorage("voiceSpeed") private var speed = VoiceSpeed.normal
    @AppStorage("voice") private var voice = ""
    @State private var voices: [VoiceOption] = []

    var body: some View {
        @Bindable var engine = engine
        Form {
            Section {
                Picker("Directions", selection: $engine.options.directions) {
                    Text("All").tag(Directions.all)
                    Text("Essential").tag(Directions.brief)
                    Text("None").tag(Directions.off)
                }
                .pickerStyle(.segmented)
                Toggle("Say the names of the streets", isOn: $engine.options.speakStreets)
                    .disabled(engine.options.directions == .off)
            } header: {
                Text("Directions")
            } footer: {
                Text("Essential: one warning near each turn and another one at it. With None the alerts still speak: that is chosen in Alerts.")
            }
            Section {
                Picker("Volume", selection: $volume) {
                    Text("Normal").tag(VoiceVolume.normal)
                    Text("Loud").tag(VoiceVolume.loud)
                    Text("Loudest").tag(VoiceVolume.loudest)
                }
                Picker("Speed", selection: $speed) {
                    Text("Slow").tag(VoiceSpeed.slow)
                    Text("Normal").tag(VoiceSpeed.normal)
                    Text("Fast").tag(VoiceSpeed.fast)
                }
                Picker("Voice", selection: $voice) {
                    Text("The best one").tag("")
                    ForEach(voices) { Text($0.name).tag($0.id) }
                }
                .pickerStyle(.navigationLink)
            } header: {
                Text("Sound")
            } footer: {
                if !voices.contains(where: \.isGood) {
                    Text("There are better voices to download in the settings of the phone: Accessibility, Read & Speak, Voices.")
                }
            }
            Section {
                Button("Try the sound", systemImage: "play.fill") { engine.trySound() }
                    .font(.headline)
            } footer: {
                Text("Music goes down while it speaks and comes back afterwards.")
            }
        }
        .settingsRows()
        .navigationTitle("Voice")
        .task {
            let language = Bundle.main.preferredLocalizations.first ?? "en"
            // iOS takes its time to list them, the first time above all.
            voices = await Task.detached {
                Voice.options(language: String(language.prefix(2)))
            }.value
            // A voice may have been deleted from the phone.
            if !voices.isEmpty, !voices.contains(where: { $0.id == voice }) { voice = "" }
        }
    }
}

struct AlertSettings: View {
    @Environment(Engine.self) private var engine

    var body: some View {
        @Bindable var engine = engine
        Form {
            Section {
                toggle(
                    "Speed cameras", "Fixed, at traffic lights and average speed",
                    $engine.options.alertCameras)
                toggle("Police", "From other drivers", $engine.options.alertPolice)
                toggle("Accidents and hazards", "From other drivers", $engine.options.alertHazards)
                toggle("Jams and closed roads", "From other drivers", $engine.options.alertJams)
            } header: {
                Text("Warn me of")
            } footer: {
                Text(
                    engine.options.asksWaze
                        ? "What other drivers report comes from Waze, which gets your approximate position. With the last three off, Waze is not asked."
                        : "Waze is not asked for anything and does not get your position.")
            }
            Section("How") {
                Picker("How", selection: $engine.options.alertSound) {
                    Text("Voice and beep").tag(AlertSound.voiceAndTone)
                    Text("Only beep").tag(AlertSound.tone)
                    Text("On the dash").tag(AlertSound.silent)
                }
                .pickerStyle(.segmented)
                Picker("How early", selection: $engine.options.alertTiming) {
                    Text("Early").tag(AlertTiming.early)
                    Text("Normal").tag(AlertTiming.normal)
                    Text("Late").tag(AlertTiming.late)
                }
            }
            Section {
                Picker("Beep when I ride too fast", selection: $engine.options.beepOverKmh) {
                    Text("Never").tag(UInt8?.none)
                    Text("From the limit").tag(UInt8?.some(0))
                    Text(verbatim: over(5)).tag(UInt8?.some(5))
                    Text(verbatim: over(10)).tag(UInt8?.some(10))
                }
                .disabled(!engine.options.alertCameras)
            } footer: {
                Text("Only close to a camera with a known limit.")
            }
        }
        .settingsRows()
        .navigationTitle("Alerts")
    }

    private func toggle(
        _ title: LocalizedStringKey, _ detail: LocalizedStringKey, _ isOn: Binding<Bool>
    ) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(detail).font(.subheadline).foregroundStyle(.secondary)
            }
        }
    }

    private func over(_ kmh: Int) -> String {
        engine.options.units == .metric
            ? "+\(kmh) km/h" : "+\(Int((Double(kmh) / 1.609).rounded())) mph"
    }
}

struct DashSettings: View {
    @Environment(Engine.self) private var engine

    var body: some View {
        @Bindable var engine = engine
        Form {
            Section {
                DashPicture(isPreview: true)
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.ink)
            } footer: {
                Text(
                    engine.status.dash == .showing
                        ? "This is on the motorcycle now."
                        : "Preview. The motorcycle adds the street, the limit and the next turn.")
            }
            Section {
                Picker("Picture", selection: $engine.options.quality) {
                    Text("Smooth").tag(Quality.smooth)
                    Text("Balanced").tag(Quality.balanced)
                    Text("Sharp").tag(Quality.sharp)
                }
                .pickerStyle(.segmented)
            } header: {
                Text("Picture")
            } footer: {
                Text("Smooth moves better. Sharp reads better. Standing still it is always sharp.")
            }
            Section {
                Picker("Map colours", selection: $engine.options.appearance) {
                    Text("Automatic").tag(Appearance.automatic)
                    Text("Day").tag(Appearance.day)
                    Text("Night").tag(Appearance.night)
                }
                Picker("Zoom at the start", selection: $engine.options.zoom) {
                    Text("Much farther").tag(Int8(-2))
                    Text("Farther").tag(Int8(-1))
                    Text("Normal").tag(Int8(0))
                    Text("Closer").tag(Int8(1))
                    Text("Much closer").tag(Int8(2))
                }
            }
            Section {
                Toggle("Limits without confirmation", isOn: $engine.options.unconfirmedLimits)
            } footer: {
                Text("Also shows the usual limit for that kind of road where nobody has noted the sign. It may be wrong.")
            }
        }
        .settingsRows()
        .navigationTitle("Dash of the motorcycle")
    }
}

extension View {
    /// Rows as tall as a glove needs.
    func settingsRows() -> some View {
        environment(\.defaultMinListRowHeight, 56)
    }
}
