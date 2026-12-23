import SwiftUI

/// The only question before the first ride. iOS asks it in two parts.
struct WelcomeScreen: View {
    @Environment(Engine.self) private var engine

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            Spacer()
            Image(systemName: "location.fill")
                .font(.system(size: 64))
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text("Trazada needs your location").font(.largeTitle.weight(.bold))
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
                Text("Continue").font(.title2.weight(.bold)).frame(maxWidth: .infinity, minHeight: 60)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.roundedRectangle(radius: 20))
        }
        .padding(24)
    }
}
