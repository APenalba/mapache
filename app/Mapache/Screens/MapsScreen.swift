import SwiftUI

/// Downloads parts of the map before leaving. The app also does it by itself on the way.
struct MapsScreen: View {
    @Environment(Engine.self) private var engine
    @State private var regions: [Region] = []
    @State private var isStuck = false

    var body: some View {
        List {
            Section {
                LabeledContent("Luxembourg and 80 km around", value: String(localized: "Included"))
            } footer: {
                Text("With the map come the speed limits and the fixed cameras. Mapache downloads by itself what is around you and along your route. Download a region here to have it without a connection.")
            }
            if isStuck {
                Label("No connection. It goes on when there is one.", systemImage: "wifi.exclamationmark")
                    .foregroundStyle(.orange)
            } else if regions.isEmpty {
                ProgressView().frame(maxWidth: .infinity)
            }
            ForEach(countries, id: \.code) { country in
                Section(country.name) {
                    ForEach(country.regions, id: \.id) { region in
                        // Only the names of regions are in their own language.
                        let isWhole = country.regions.count == 1
                        RegionRow(region: region, name: isWhole ? country.name : region.name)
                    }
                }
            }
        }
        .environment(\.defaultMinListRowHeight, 60)
        .navigationTitle("Maps")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            engine.showRegions()
            while !Task.isCancelled {
                regions = await engine.regions()
                isStuck = engine.isDownloadStuck
                try? await Task.sleep(for: .milliseconds(700))
            }
        }
    }

    private var countries: [(code: String, name: String, regions: [Region])] {
        let countries = Dictionary(grouping: regions, by: \.country).map { code, regions in
            (
                code: code,
                name: Locale.current.localizedString(forRegionCode: code) ?? code,
                regions: regions.sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
            )
        }
        return countries.sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
    }
}

private struct RegionRow: View {
    @Environment(Engine.self) private var engine
    let region: Region
    let name: String

    var body: some View {
        Button {
            if region.isDownloading {
                engine.remove(region: region)
            } else {
                engine.download(region: region)
            }
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(name)
                    if region.isDownloading {
                        ProgressView(value: Double(region.kept), total: Double(region.count))
                    } else {
                        Text(Int64(region.bytes), format: .byteCount(style: .file))
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Image(systemName: symbol)
                    .font(.title2)
                    .foregroundStyle(isComplete ? Color.secondary : .accentColor)
                    .accessibilityLabel(action)
            }
            .contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .disabled(isComplete)
        .swipeActions {
            if region.kept > 0 {
                Button("Remove", systemImage: "trash", role: .destructive) {
                    engine.remove(region: region)
                }
            }
        }
    }

    private var isComplete: Bool { region.kept == region.count }

    private var symbol: String {
        if isComplete { return "checkmark.circle.fill" }
        return region.isDownloading ? "xmark.circle" : "arrow.down.circle"
    }

    private var action: LocalizedStringKey {
        if isComplete { return "Downloaded" }
        return region.isDownloading ? "Cancel" : "Download"
    }
}
