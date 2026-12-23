import SwiftUI

/// The guided test of the dash. It goes on with the phone locked: only closing it stops it.
struct TestScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let step = engine.status.test {
                    if step.isOver { finished(step.findings) } else { running(step) }
                } else {
                    introduction
                }
            }
            .padding(20)
            .navigationTitle("Guided test")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") {
                        engine.stopTest()
                        dismiss()
                    }
                }
            }
        }
        .interactiveDismissDisabled()
    }

    private var isReady: Bool {
        engine.status.dash == .showing || engine.status.dash == .waiting
    }

    private var introduction: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Do it once, parked and with the ignition on.").font(.title2.weight(.semibold))
            Text("It tries what this dash can do and asks you what you see. The answers become settings. The last step is five minutes with the phone locked.")
                .font(.title3)
            Spacer()
            if !isReady {
                Label("Waiting for the dash", systemImage: "power")
                    .font(.title3)
                    .foregroundStyle(.secondary)
            } else if engine.status.dash == .waiting {
                Label("Press HOME on the motorcycle", systemImage: "house")
                    .font(.title3.weight(.semibold))
            }
            bigButton("Start", tint: .accentColor, ink: .onAccent) { engine.startTest() }
                .disabled(!isReady)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func running(_ step: TestStep) -> some View {
        VStack(spacing: 20) {
            Text(verbatim: "\(step.number)")
                .font(.system(size: 120, weight: .bold, design: .rounded))
                .accessibilityLabel("Step \(Int(step.number)) of \(Int(step.count))")
            ProgressView(value: Double(step.number), total: Double(max(step.count, step.number, 1)))
                .accessibilityHidden(true)
            ScrollView {
                Text(step.text)
                    .font(.title2)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            Text(Duration.seconds(Int(step.remainingS)).formatted(.time(pattern: .minuteSecond)))
                .font(.title.monospacedDigit())
                .foregroundStyle(.secondary)
            if step.question {
                HStack(spacing: 12) {
                    bigButton("No", tint: .red) { engine.answerTest(false) }
                    bigButton("Yes", tint: .green) { engine.answerTest(true) }
                }
            }
        }
    }

    private func finished(_ findings: [String]) -> some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("Done").font(.largeTitle.weight(.bold))
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(findings.enumerated()), id: \.offset) { Text($0.element) }
                }
                .font(.title3)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            ShareLogButton(isBig: true)
        }
    }

    private func bigButton(
        _ title: LocalizedStringKey, tint: Color, ink: Color = .white,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Text(title)
                .font(.title.weight(.bold))
                .foregroundStyle(ink)
                .frame(maxWidth: .infinity, minHeight: 72)
        }
        .buttonStyle(.borderedProminent)
        .buttonBorderShape(.roundedRectangle(radius: 20))
        .tint(tint)
    }
}
