import SwiftUI

/// The panel at the bottom. With very large text it scrolls instead of covering the map.
struct PanelFrame<Content: View>: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @ViewBuilder let content: Content

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 32, style: .continuous)
        Group {
            if typeSize.isAccessibilitySize {
                ScrollView { content.padding(14) }
                    .containerRelativeFrame(.vertical) { height, _ in height * 0.5 }
            } else {
                content.padding(14)
            }
        }
        .frame(maxWidth: .infinity)
        .clipShape(shape)
        .solid(in: shape)
    }
}

/// Where to go, without a trip.
struct HomePanel: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.scenePhase) private var phase
    @State private var hasLink = false
    let search: (SearchScreen.Purpose) -> Void
    let settings: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                Button { search(.go) } label: {
                    Label("Where to?", systemImage: "magnifyingglass")
                        .font(.headline)
                        .lineLimit(2)
                        .minimumScaleFactor(0.6)
                        .padding(.horizontal, 18)
                        .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                        .background(Color.quiet, in: .rect(cornerRadius: 28, style: .continuous))
                        .contentShape(.rect(cornerRadius: 28))
                }
                Button(action: settings) {
                    Image(systemName: "gearshape.fill")
                        .font(.title3)
                        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                        .frame(width: 56, height: 56)
                        .background(Color.quiet, in: .circle)
                        .contentShape(.circle)
                }
                .accessibilityLabel("Settings")
            }
            let sides =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
            sides {
                PlaceTile(
                    title: "Home", symbol: "house.fill", place: engine.places.home,
                    choose: { search(.home) }, remove: { engine.places.home = nil })
                PlaceTile(
                    title: "Work", symbol: "briefcase.fill", place: engine.places.work,
                    choose: { search(.work) }, remove: { engine.places.work = nil })
            }
            .fixedSize(horizontal: false, vertical: true)
            if hasLink || !engine.places.favourites.isEmpty || !recents.isEmpty { chips }
        }
        .buttonStyle(.press)
        .foregroundStyle(.primary)
        .task(id: phase) {
            if phase == .active { hasLink = await engine.hasCopiedLink() }
        }
    }

    private var recents: [PlaceInfo] { Array(engine.places.otherRecents.prefix(3)) }

    private var chips: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                if hasLink {
                    chip("Go to the copied link", symbol: "link") {
                        hasLink = false
                        engine.goToCopiedLink()
                    }
                    .foregroundStyle(Color.brand)
                }
                ForEach(engine.places.favourites) { place in
                    chip("\(place.name)", symbol: "star.fill") { engine.go(to: place) }
                }
                ForEach(recents) { place in
                    chip("\(place.name)", symbol: "clock") { engine.go(to: place) }
                }
            }
        }
        .scrollIndicators(.hidden)
        // To the very edge of the panel.
        .contentMargins(.horizontal, 14, for: .scrollContent)
        .padding(.horizontal, -14)
    }

    private func chip(
        _ title: LocalizedStringKey, symbol: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: symbol).imageScale(.small)
                Text(title).lineLimit(1)
            }
            .font(.subheadline.weight(.medium))
            .padding(.horizontal, 16)
            .frame(maxWidth: 260, minHeight: 52)
            .fixedSize(horizontal: true, vertical: false)
            .background(Color.quiet, in: .capsule)
            .contentShape(.capsule)
        }
    }
}

/// Home or Work. Holding it changes or removes the place.
private struct PlaceTile: View {
    @Environment(Engine.self) private var engine
    @State private var isRemoving = false
    let title: LocalizedStringKey
    let symbol: String
    let place: PlaceInfo?
    let choose: () -> Void
    let remove: () -> Void

    var body: some View {
        Button {
            if let place { engine.go(to: place) } else { choose() }
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                Label(title, systemImage: symbol).font(.headline)
                Group {
                    if let place { Text(place.name) } else { Text("Tap to set") }
                }
                .font(.subheadline)
                .lineLimit(1)
                .opacity(0.9)
            }
            .foregroundStyle(place == nil ? Color.primary : .onAccent)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, minHeight: 76, maxHeight: .infinity, alignment: .leading)
            .background(
                place == nil ? Color.quiet : .brand,
                in: .rect(cornerRadius: 22, style: .continuous))
            .contentShape(.rect(cornerRadius: 22))
        }
        .contextMenu {
            Button("Change", systemImage: "pencil", action: choose)
            if place != nil {
                Button("Remove", systemImage: "trash", role: .destructive) { isRemoving = true }
            }
        }
        .confirmationDialog("Remove this place?", isPresented: $isRemoving, titleVisibility: .visible) {
            Button("Remove", role: .destructive, action: remove)
        } message: {
            if let place { Text(place.address) }
        }
    }
}

/// What a held finger found.
struct PickedPlace: View {
    let place: PlaceInfo
    let go: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(place.name).font(.title3.weight(.bold)).lineLimit(2)
                    if !place.detail.isEmpty {
                        Text(place.detail).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .padding(.top, 6)
                Spacer()
                StarButton(place: place)
            }
            .padding(.leading, 6)
            HStack(spacing: 10) {
                Button(action: cancel) { Text("Cancel").panelAction(.quiet, .primary) }
                Button(action: go) { Text("Go here").panelAction(.brand, .onAccent) }
            }
            .buttonStyle(.press)
        }
    }
}

extension PlaceInfo {
    /// What tells it from another place under a title of its own.
    var address: String { detail.isEmpty ? name : "\(name), \(detail)" }
}

extension Places {
    /// The same place wherever it is kept, with another name.
    mutating func replace(_ old: PlaceInfo, with new: PlaceInfo) {
        var places = self
        if places.home == old { places.home = new }
        if places.work == old { places.work = new }
        places.favourites = places.favourites.map { $0 == old ? new : $0 }
        places.recents = places.recents.map { $0 == old ? new : $0 }
        if places != self { self = places }
    }
}
