import SwiftUI

struct MainScreen: View {
    @Environment(Engine.self) private var engine
    @State private var sheet: Sheet?

    enum Sheet: Identifiable {
        case search(SearchScreen.Purpose), map, settings, maps

        var id: String { "\(self)" }
    }

    var body: some View {
        @Bindable var engine = engine
        NavigationStack {
            List {
                Section {
                    DashPicture()
                        .listRowInsets(EdgeInsets())
                    LinkState(status: engine.status)
                    if engine.status.openingLink {
                        HStack(spacing: 12) {
                            ProgressView()
                            Text("Looking for the place in the link")
                        }
                        .frame(minHeight: 60)
                    }
                    if engine.permission != .authorizedAlways || !engine.seesWholePosition {
                        PermissionWarning()
                    }
                }
                if let trip = engine.status.trip {
                    TripSections(trip: trip) { sheet = .map }
                    Section { searchButton("Change destination") }
                } else {
                    Section {
                        searchButton("Where to?")
                        HStack(spacing: 12) {
                            homeButton
                            workButton
                        }
                        .listRowInsets(EdgeInsets(top: 12, leading: 16, bottom: 12, trailing: 16))
                        bigButton("Look at the map", symbol: "map") { sheet = .map }
                    }
                    PlaceSection(title: "Favourites", places: engine.places.favourites) { go($0) }
                    PlaceSection(title: "Recent", places: engine.places.otherRecents) { go($0) }
                }
            }
            .contentMargins(.top, 8, for: .scrollContent)
            .navigationTitle(Text(verbatim: "Mapache"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { ShareLogButton() }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Settings", systemImage: "gearshape") { sheet = .settings }
                }
            }
        }
        .fullScreenCover(item: $sheet) { sheet in
            switch sheet {
            case .search(let purpose): SearchScreen(purpose: purpose)
            case .map: MapScreen()
            case .settings: SettingsScreen()
            case .maps: NavigationStack { MapsScreen() }
            }
        }
        .fullScreenCover(isPresented: .constant(engine.permission == .notDetermined)) {
            WelcomeScreen()
        }
        .alert("Save that place in Mapache first.", isPresented: $engine.isPlaceMissing) {}
        .alert(
            "That link has no place Mapache understands",
            isPresented: Binding { engine.linkProblem != nil } set: { _ in engine.linkProblem = nil }
        ) {
        } message: {
            Text("Copy the link of a place in Google Maps, Apple Maps or Waze and try again.")
        }
        #if DEBUG
            .onAppear {
                switch Demo.screen {
                case "search": sheet = .search(.go)
                case "map", "around": sheet = .map
                case "settings": sheet = .settings
                case "maps": sheet = .maps
                default: break
                }
            }
        #endif
    }

    private func searchButton(_ title: LocalizedStringKey) -> some View {
        bigButton(title, symbol: "magnifyingglass") { sheet = .search(.go) }
    }

    private func bigButton(
        _ title: LocalizedStringKey, symbol: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Label(title, systemImage: symbol)
                .font(.title2.weight(.semibold))
                .frame(maxWidth: .infinity, minHeight: 64, alignment: .leading)
                .contentShape(.rect)
        }
    }

    private var homeButton: some View {
        BigPlaceButton(
            title: "Home", symbol: "house.fill", place: engine.places.home,
            go: go, choose: { sheet = .search(.home) }, remove: { engine.places.home = nil })
    }

    private var workButton: some View {
        BigPlaceButton(
            title: "Work", symbol: "briefcase.fill", place: engine.places.work,
            go: go, choose: { sheet = .search(.work) }, remove: { engine.places.work = nil })
    }

    private func go(_ place: PlaceInfo) {
        engine.go(to: place)
    }
}

/// Exactly what the dash shows.
private struct DashPicture: View {
    @Environment(Engine.self) private var engine
    @State private var picture: UIImage?

    var body: some View {
        ZStack {
            Color.black
            if let picture {
                Image(uiImage: picture).resizable()
            } else {
                Image(systemName: "map")
                    .font(.largeTitle)
                    .foregroundStyle(.gray)
            }
        }
        .aspectRatio(2, contentMode: .fit)
        .accessibilityElement()
        .accessibilityLabel("Picture on the dash")
        .task(id: engine.isVisible) {
            while engine.isVisible, !Task.isCancelled {
                picture = await engine.preview()
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }
}

/// How the link is doing and what to do next.
private struct LinkState: View {
    let status: Status

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label {
                Text(title).font(.title3.weight(.semibold))
            } icon: {
                Image(systemName: symbol).foregroundStyle(colour)
            }
            Text(hint).foregroundStyle(.secondary)
            if let alert = status.alert {
                Label(alert, systemImage: "exclamationmark.triangle.fill")
                    .font(.headline)
                    .foregroundStyle(.orange)
            }
            if let map = mapHint {
                Label(map, systemImage: "map").foregroundStyle(.secondary)
            }
            if status.traffic == .failing {
                Label("No traffic information right now", systemImage: "wifi.exclamationmark")
                    .foregroundStyle(.secondary)
            }
            if status.waze == .failing {
                Label("No Waze alerts right now", systemImage: "wifi.exclamationmark")
                    .foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private var mapHint: LocalizedStringKey? {
        switch status.map {
        case .complete, nil: nil
        case .coming: "Downloading the map of this area"
        case .roadsOnly: "The map has no speed limits or fixed cameras here"
        case .unknown: "There is no map of this area yet. It needs a connection."
        }
    }

    private var title: LocalizedStringKey {
        switch status.dash {
        case .absent: "Switch the motorcycle on"
        case .connecting: "Connecting to the dash"
        case .waiting: "Press HOME on the motorcycle"
        case .showing: "The map is on the dash"
        case .contested: "Another app is using the dash"
        }
    }

    private var hint: LocalizedStringKey {
        switch status.dash {
        case .absent: "The map appears by itself, also with the phone locked."
        case .connecting: "It takes a couple of seconds."
        case .waiting: "The dash is ready and waits for you to open its map page."
        case .showing: "You can lock the phone and put it away."
        case .contested: "Close StreetCross, Pillion and Y-Connect. If it stays like this, switch the motorcycle off and on."
        }
    }

    private var symbol: String {
        switch status.dash {
        case .absent: "power"
        case .connecting: "ellipsis.circle"
        case .waiting: "hand.tap.fill"
        case .showing: "checkmark.circle.fill"
        case .contested: "exclamationmark.octagon.fill"
        }
    }

    private var colour: Color {
        switch status.dash {
        case .absent, .connecting: .secondary
        case .waiting: .orange
        case .showing: .green
        case .contested: .red
        }
    }
}

private struct PermissionWarning: View {
    @Environment(Engine.self) private var engine
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        } label: {
            Label {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Set the location to Always and precise").font(.headline)
                    Text("Without it the map cannot start with the phone locked. Tap to open Settings.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "location.slash.fill").foregroundStyle(.orange)
            }
            .frame(minHeight: 60)
        }
        .foregroundStyle(.primary)
    }
}

private struct BigPlaceButton: View {
    let title: LocalizedStringKey
    let symbol: String
    let place: PlaceInfo?
    let go: (PlaceInfo) -> Void
    let choose: () -> Void
    let remove: () -> Void

    var body: some View {
        Button {
            if let place { go(place) } else { choose() }
        } label: {
            VStack(spacing: 6) {
                Image(systemName: symbol).font(.title)
                Text(title).font(.title3.weight(.semibold))
                if place == nil {
                    Text("Tap to set").font(.subheadline).foregroundStyle(Color.secondary)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 88)
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.roundedRectangle(radius: 20))
        .contextMenu {
            Button("Change", systemImage: "pencil", action: choose)
            if place != nil {
                Button("Remove", systemImage: "trash", role: .destructive, action: remove)
            }
        }
    }
}
