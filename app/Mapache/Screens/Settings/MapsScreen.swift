import SwiftUI

/// Downloads parts of the map before leaving. The app also does it by itself on the way.
struct MapsScreen: View {
    @Environment(Engine.self) private var engine
    @State private var regions: [Region] = []
    @State private var isStuck = false
    @State private var isFull = false
    @State private var text = ""

    private struct Country: Identifiable {
        let id: String
        let name: String
        let regions: [Region]
    }

    var body: some View {
        List {
            if text.isEmpty {
                Section {
                    ForEach(onPhone, id: \.id) { RegionRow(region: $0, name: name($0)) }
                    if onPhone.isEmpty, !regions.isEmpty {
                        Text("No region yet").foregroundStyle(.secondary)
                    }
                } header: {
                    Text("On the phone")
                } footer: {
                    Text("Maps include roads, speed limits and fixed cameras. Mapache downloads what is around you and along your route, and keeps it up to date. Download a region to have all of it without signal.")
                }
                if isFull {
                    Label("The phone has no room for the map", systemImage: "externaldrive.badge.xmark")
                        .font(.subheadline.weight(.semibold))
                } else if isStuck {
                    Label(
                        "No connection. The download resumes when you are back online.",
                        systemImage: "wifi.slash"
                    )
                    .font(.subheadline.weight(.semibold))
                } else if regions.isEmpty {
                    HStack(spacing: 12) {
                        ProgressView()
                        Text("Fetching the list of maps")
                    }
                }
                if !regions.isEmpty {
                    Section("Countries") {
                        ForEach(countries) { country in
                            if country.regions.count == 1, let region = country.regions.first {
                                RegionRow(region: region, name: name(region))
                            } else {
                                DisclosureGroup {
                                    ForEach(country.regions, id: \.id) {
                                        RegionRow(
                                            region: $0,
                                            name: $0.isWhole
                                                ? String(localized: "The whole country") : $0.name)
                                    }
                                } label: {
                                    Text(country.name).font(.headline)
                                }
                            }
                        }
                    }
                }
            } else {
                ForEach(found, id: \.id) { RegionRow(region: $0, name: name($0)) }
            }
        }
        .overlay {
            if !text.isEmpty, found.isEmpty { ContentUnavailableView.search(text: text) }
        }
        .settingsRows()
        .searchable(text: $text, prompt: "Country or region")
        .navigationTitle("Offline maps")
        .task {
            engine.showRegions()
            while !Task.isCancelled {
                regions = await engine.regions()
                isStuck = engine.isDownloadStuck
                isFull = engine.isStorageFull
                try? await Task.sleep(for: .milliseconds(700))
            }
        }
    }

    /// What the rider asked for. Pieces that came along the way are nobody's region.
    private var onPhone: [Region] {
        regions.filter { $0.isDownloading || $0.count > 0 && $0.kept == $0.count }
            .sorted { name($0).localizedCompare(name($1)) == .orderedAscending }
    }

    private var found: [Region] {
        regions.filter { name($0).localizedStandardContains(text) }
            .sorted { name($0).localizedCompare(name($1)) == .orderedAscending }
    }

    /// The regions of a country go under it. Neighbours that come together are a row of their own.
    private var countries: [Country] {
        Dictionary(grouping: regions) { region in
            region.country.isEmpty || region.countries.count > 1 ? region.id : region.country
        }
        .map { id, regions in
            let whole = regions.filter(\.isWhole)
            let parts = regions.filter { !$0.isWhole }
                .sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
            let title = whole.first.map(name) ?? countryName(id)
            return Country(id: id, name: title, regions: whole + parts)
        }
        .sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
    }

    private func countryName(_ code: String) -> String {
        Locale.current.localizedString(forRegionCode: code) ?? code
    }

    /// The core names regions in their own language, and countries only by their codes.
    private func name(_ region: Region) -> String {
        let countries = region.countries.map(countryName).formatted(.list(type: .and))
        if region.countries.isEmpty { return region.name }
        return region.isWhole ? countries : "\(region.name), \(countries)"
    }
}

private struct RegionRow: View {
    @Environment(Engine.self) private var engine
    @State private var isRemoving = false
    @State private var isCancelling = false
    let region: Region
    let name: String

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(name)
                if region.isDownloading {
                    ProgressView(value: Double(region.kept), total: Double(max(region.count, 1)))
                        .accessibilityLabel("Downloading")
                } else {
                    Text(Int64(region.bytes), format: .byteCount(style: .file))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 0)
            if region.isDownloading {
                button("Cancel", symbol: "xmark.circle.fill", .secondary) {
                    if region.kept > 0 { isCancelling = true } else { engine.cancel(region: region) }
                }
            } else if isComplete {
                button("Remove", symbol: "trash", .secondary) { isRemoving = true }
            } else {
                button("Download", symbol: "arrow.down.circle.fill", .brand) {
                    engine.download(region: region)
                }
            }
        }
        .confirmationDialog(
            "Remove this map?", isPresented: $isRemoving, titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) { engine.remove(region: region) }
        } message: {
            Text(verbatim: name)
        }
        .confirmationDialog(
            "Stop the download?", isPresented: $isCancelling, titleVisibility: .visible
        ) {
            Button("Keep what is here") { engine.cancel(region: region) }
            Button("Remove what is here", role: .destructive) { engine.remove(region: region) }
            Button("Keep downloading", role: .cancel) {}
        } message: {
            Text(verbatim: name)
        }
    }

    private var isComplete: Bool { region.count > 0 && region.kept == region.count }

    private func button(
        _ title: LocalizedStringKey, symbol: String, _ colour: Color, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.title2)
                .foregroundStyle(colour)
                .frame(width: 48, height: 48)
                .contentShape(.rect)
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(title)
    }
}
