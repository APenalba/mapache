import SwiftUI

struct AboutScreen: View {
    @Environment(Engine.self) private var engine

    var body: some View {
        List {
            Section {
                LabeledContent("Version", value: AppFacts.version)
                if let ends = engine.signatureEnds {
                    LabeledContent("Stops opening") {
                        Text(ends, format: .dateTime.weekday(.wide).day().month().hour().minute())
                    }
                }
            } footer: {
                if engine.signatureEnds != nil {
                    Text("Apple's free signature lasts seven days. SideStore renews it.")
                }
            }
            Section("Where the data comes from") {
                source(
                    "OpenStreetMap", "Roads, limits and cameras. © OpenStreetMap contributors, ODbL",
                    "https://www.openstreetmap.org/copyright")
                source(
                    "OpenFreeMap", "Map of the areas not downloaded. © OpenMapTiles",
                    "https://openfreemap.org")
                source("Google Maps", "Search, routes and traffic", "https://maps.google.com")
                source("Waze", "What other drivers report", "https://www.waze.com")
                source(
                    "Valhalla, Photon", "Routes and search when Google does not answer",
                    "https://photon.komoot.io")
            }
            Section {
                if let url = URL(string: "https://github.com/APenalba/mapache") {
                    Link("Source code", destination: url)
                }
                if Licences.file != nil {
                    NavigationLink("Licences") { Licences() }
                }
            } footer: {
                Text("Mapache is a personal project. It is not made, approved or supported by Yamaha, Garmin, Google or Waze.")
            }
        }
        .settingsRows()
        .navigationTitle("About")
    }

    @ViewBuilder private func source(
        _ name: String, _ what: LocalizedStringKey, _ address: String
    ) -> some View {
        if let url = URL(string: address) {
            Link(destination: url) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: name).foregroundStyle(Color.primary)
                    Text(what).font(.subheadline).foregroundStyle(Color.secondary)
                }
            }
        }
    }
}

private struct Licences: View {
    static let file = Bundle.main.url(forResource: "Licences", withExtension: "txt")

    @State private var lines: [String] = []

    var body: some View {
        // Thousands of lines: as one text it would take seconds to lay out.
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(lines.indices, id: \.self) { Text(verbatim: lines[$0]) }
            }
            .font(.footnote)
            .padding(16)
        }
        .overlay { if lines.isEmpty { ProgressView() } }
        .navigationTitle("Licences")
        .navigationBarTitleDisplayMode(.inline)
        .task { lines = await Self.read() }
    }

    private nonisolated static func read() async -> [String] {
        guard let file = await Self.file, let text = try? String(contentsOf: file, encoding: .utf8) else {
            return []
        }
        return text.components(separatedBy: "\n")
    }
}
