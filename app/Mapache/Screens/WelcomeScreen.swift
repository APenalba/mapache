import SwiftUI

extension Color {
    /// Text over the accent colour, which is dark by day and bright at night.
    static let onAccent = Color(.systemBackground)
}

/// The only question before the first ride. iOS asks it in two parts.
struct WelcomeScreen: View {
    @Environment(Engine.self) private var engine

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            Spacer()
            Image("Logo")
                .resizable()
                .frame(width: 112, height: 112)
                .clipShape(.rect(cornerRadius: 26, style: .continuous))
                .accessibilityHidden(true)
            Text("Mapache needs your location").font(.largeTitle.weight(.bold))
            Text("It draws the map around you while the phone is locked in your pocket. The GPS goes off ten minutes after the motorcycle.")
                .font(.title3)
            VStack(alignment: .leading, spacing: 12) {
                Label("First, tap Allow While Using App", systemImage: "1.circle.fill")
                Label("Then, tap Change to Always Allow", systemImage: "2.circle.fill")
            }
            .font(.title3.weight(.semibold))
            Spacer()
            Button {
                engine.askPermission()
            } label: {
                Text("Continue")
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.onAccent)
                    .frame(maxWidth: .infinity, minHeight: 60)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.roundedRectangle(radius: 20))
        }
        .padding(24)
    }
}
