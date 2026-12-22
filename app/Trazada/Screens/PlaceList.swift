import SwiftUI

struct PlaceSection: View {
    let title: LocalizedStringKey
    let places: [PlaceInfo]
    let choose: (PlaceInfo) -> Void

    var body: some View {
        if !places.isEmpty {
            Section(title) {
                ForEach(places) { place in
                    PlaceRow(place: place) { choose(place) }
                }
            }
        }
    }
}

/// A place to tap. Swiping or holding it saves it as home, work or favourite.
struct PlaceRow: View {
    @Environment(Engine.self) private var engine
    let place: PlaceInfo
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            VStack(alignment: .leading, spacing: 4) {
                Text(place.name).font(.title3.weight(.medium))
                if !place.detail.isEmpty {
                    Text(place.detail).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            .contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .swipeActions(edge: .trailing) { actions }
        .contextMenu {
            actions
            if engine.places.recents.contains(place) {
                Button("Forget", systemImage: "trash", role: .destructive) {
                    engine.places.recents.removeAll { $0 == place }
                }
            }
        }
    }

    @ViewBuilder private var actions: some View {
        let isFavourite = engine.places.isFavourite(place)
        Button(
            isFavourite ? "Remove favourite" : "Favourite",
            systemImage: isFavourite ? "star.slash" : "star"
        ) {
            engine.places.toggleFavourite(place)
        }
        .tint(.orange)
        Button("Home", systemImage: "house") { engine.places.home = place }
            .tint(.blue)
        Button("Work", systemImage: "briefcase") { engine.places.work = place }
            .tint(.indigo)
    }
}
