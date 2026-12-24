import SwiftUI

extension Color {
    /// Not `accentColor`, which is blue wherever the catalogue has no say.
    static let brand = Color("AccentColor")
    /// The dash card and what belongs to it, the same by day and by night.
    static let ink = routeEdge
    /// Text over the accent colour, which is dark by day and bright at night.
    static let onAccent = Color(.systemBackground)
    static let warning = Color(red: 1, green: 0.77, blue: 0.24)
    /// Dark enough for white text in the sun.
    static let ending = Color(red: 0.84, green: 0.17, blue: 0.22)
}

extension View {
    /// What floats over the map: the glass of iOS 26, or a material before it.
    @ViewBuilder func floating(in shape: some Shape) -> some View {
        if #available(iOS 26, *) {
            glassEffect(.regular.tint(Color(.systemBackground).opacity(0.72)), in: shape)
        } else {
            solid(in: shape)
        }
    }

    /// For what is large and has to be read in the sun.
    func solid(in shape: some Shape) -> some View {
        background(
            AnyShapeStyle(
                Material.ultraThick.shadow(.drop(color: .black.opacity(0.25), radius: 8, y: 2))),
            in: shape)
    }

    /// An action of the panel, big enough for gloves.
    func panelAction(_ colour: Color, _ text: Color) -> some View {
        font(.headline)
            .foregroundStyle(text)
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity, minHeight: 56)
            .background(colour, in: .rect(cornerRadius: 28, style: .continuous))
            .contentShape(.rect(cornerRadius: 28, style: .continuous))
    }
}

extension Color {
    /// Behind the quieter buttons of the panel.
    static let quiet = Color(.tertiarySystemFill)
}

struct PressStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var isStill

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.75 : 1)
            .scaleEffect(configuration.isPressed && !isStill ? 0.97 : 1)
            .animation(.easeOut(duration: 0.15), value: configuration.isPressed)
    }
}

extension ButtonStyle where Self == PressStyle {
    static var press: PressStyle { PressStyle() }
}

/// Big enough for gloves.
struct RoundButton: View {
    let title: LocalizedStringKey
    let symbol: String
    let action: () -> Void

    init(_ title: LocalizedStringKey, symbol: String, action: @escaping () -> Void) {
        (self.title, self.symbol, self.action) = (title, symbol, action)
    }

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.title3.weight(.semibold))
                .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                .foregroundStyle(Color.brand)
                .frame(width: 56, height: 56)
                .contentShape(.circle)
                .floating(in: .circle)
        }
        .buttonStyle(.press)
        .accessibilityLabel(title)
    }
}

/// The star that keeps a place.
struct StarButton: View {
    @Environment(Engine.self) private var engine
    let place: PlaceInfo

    var body: some View {
        let isFavourite = engine.places.isFavourite(place)
        Button {
            engine.places.toggleFavourite(place)
        } label: {
            Image(systemName: isFavourite ? "star.fill" : "star")
                .font(.title2)
                .foregroundStyle(isFavourite ? Color.brand : .primary)
                .frame(width: 52, height: 52)
                .contentShape(.rect)
        }
        .buttonStyle(.press)
        .accessibilityLabel(isFavourite ? "Remove favourite" : "Save as favourite")
    }
}
