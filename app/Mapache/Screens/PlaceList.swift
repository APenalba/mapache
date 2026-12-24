import SwiftUI

struct PlaceSection: View {
    let title: LocalizedStringKey
    let symbol: String
    let places: [PlaceInfo]
    let choose: (PlaceInfo) -> Void
    var move: ((IndexSet, Int) -> Void)?

    var body: some View {
        if !places.isEmpty {
            Section(title) {
                ForEach(places) { place in
                    PlaceRow(place: place, symbol: symbol) { choose(place) }
                }
                .onMove(perform: move)
            }
        }
    }
}

/// A place to tap, with a menu to save it.
struct PlaceRow: View {
    @Environment(Engine.self) private var engine
    let place: PlaceInfo
    var symbol = "mappin"
    let choose: () -> Void
    @State private var replacing: Spot?
    @State private var isRenaming = false
    @State private var newName = ""

    private enum Spot { case home, work }

    var body: some View {
        HStack(spacing: 4) {
            Button(action: choose) {
                HStack(spacing: 14) {
                    IconTile(symbol: symbol)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(place.name).font(.headline).lineLimit(2)
                        if !place.detail.isEmpty {
                            Text(place.detail).font(.subheadline).foregroundStyle(.secondary)
                                .lineLimit(2)
                        }
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            Menu {
                actions
            } label: {
                Image(systemName: "ellipsis")
                    .font(.headline)
                    .foregroundStyle(Color.secondary)
                    .frame(width: 48, height: 52)
                    .contentShape(.rect)
            }
            .accessibilityLabel("Save or change")
        }
        .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 4))
        .confirmationDialog(
            replacing == .work ? "Change the place of Work?" : "Change the place of Home?",
            isPresented: Binding { replacing != nil } set: { if !$0 { replacing = nil } },
            titleVisibility: .visible, presenting: replacing
        ) { spot in
            Button("Change") { save(as: spot) }
        } message: { spot in
            Text("Now it is \(saved(spot)?.address ?? "")")
        }
        .alert("Name of the favourite", isPresented: $isRenaming) {
            TextField("Name", text: $newName)
            Button("Cancel", role: .cancel) {}
            Button("Save") { rename() }
        }
    }

    @ViewBuilder private var actions: some View {
        let isFavourite = engine.places.isFavourite(place)
        Button(
            isFavourite ? "Remove favourite" : "Save as favourite",
            systemImage: isFavourite ? "star.slash" : "star"
        ) {
            engine.places.toggleFavourite(place)
        }
        if engine.places.favourites.contains(place) {
            Button("Rename", systemImage: "pencil") {
                newName = place.name
                isRenaming = true
            }
        }
        Button("Save as Home", systemImage: "house") { ask(.home) }
        Button("Save as Work", systemImage: "briefcase") { ask(.work) }
        if engine.places.recents.contains(place) {
            Button("Forget", systemImage: "trash", role: .destructive) {
                engine.places.recents.removeAll { $0 == place }
            }
        }
    }

    private func saved(_ spot: Spot) -> PlaceInfo? {
        spot == .home ? engine.places.home : engine.places.work
    }

    private func ask(_ spot: Spot) {
        if saved(spot) == nil { save(as: spot) } else { replacing = spot }
    }

    private func save(as spot: Spot) {
        switch spot {
        case .home: engine.places.home = place
        case .work: engine.places.work = place
        }
    }

    private func rename() {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, let index = engine.places.favourites.firstIndex(of: place) else {
            return
        }
        engine.places.favourites[index].name = name
    }
}

/// The symbol of a row, in the colours of the dash card.
struct IconTile: View {
    let symbol: String

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 16, weight: .semibold))
            .foregroundStyle(Color.route)
            .frame(width: 36, height: 36)
            .background(Color.ink, in: .rect(cornerRadius: 10, style: .continuous))
            .accessibilityHidden(true)
    }
}
