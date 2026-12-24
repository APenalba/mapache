import SwiftUI
import UniformTypeIdentifiers

struct SearchScreen: View {
    enum Purpose { case go, home, work }

    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    let purpose: Purpose
    @State private var text = ""
    @State private var results: SearchResults?
    @State private var isTyping = true

    var body: some View {
        NavigationStack {
            List {
                if text.isEmpty {
                    if purpose == .go {
                        Section {
                            HStack {
                                Text("A link from Google Maps, Apple Maps or Waze")
                                Spacer()
                                PasteButton(supportedContentTypes: [.url, .plainText], payloadAction: paste)
                            }
                            .frame(minHeight: 60)
                        }
                    }
                    PlaceSection(title: "Recent", places: engine.places.recents, choose: choose)
                } else if let results {
                    ForEach(results.places) { place in
                        PlaceRow(place: place) { choose(place) }
                    }
                }
            }
            .overlay { if !text.isEmpty { emptiness } }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
            .searchable(
                text: $text, isPresented: $isTyping,
                placement: .navigationBarDrawer(displayMode: .always), prompt: "Address or place")
            .onSubmit(of: .search) { engine.searchNow(text) }
            .autocorrectionDisabled()
        }
        .task(id: text) { await search() }
        .onDisappear { engine.search("") }
        #if DEBUG
            .onAppear { if Demo.screen == "search" { text = Demo.query } }
        #endif
    }

    private var title: LocalizedStringKey {
        switch purpose {
        case .go: "Where to?"
        case .home: "Choose your home"
        case .work: "Choose your work"
        }
    }

    @ViewBuilder private var emptiness: some View {
        if let results, !results.searching, results.places.isEmpty {
            if results.failed {
                ContentUnavailableView(
                    "No answer", systemImage: "wifi.exclamationmark",
                    description: Text("Check the signal and try again."))
            } else {
                ContentUnavailableView.search(text: text)
            }
        } else if results?.places.isEmpty ?? true {
            ProgressView()
        }
    }

    private func search() async {
        if text.isEmpty {
            results = nil
            engine.search("")
            return
        }
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled else { return }
        engine.search(text)
        while !Task.isCancelled {
            let latest = engine.searchResults()
            if latest.text == text || !latest.places.isEmpty { results = latest }
            if latest.text == text, !latest.searching { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    private func choose(_ place: PlaceInfo) {
        switch purpose {
        case .go: engine.go(to: place)
        case .home: engine.places.home = place
        case .work: engine.places.work = place
        }
        dismiss()
    }

    private func paste(_ items: [NSItemProvider]) {
        guard let item = items.first else { return }
        let use: @Sendable (String?) -> Void = { text in
            Task { @MainActor in
                engine.go(toLink: text ?? "")
                dismiss()
            }
        }
        if item.canLoadObject(ofClass: URL.self) {
            _ = item.loadObject(ofClass: URL.self) { url, _ in use(url?.absoluteString) }
        } else {
            _ = item.loadObject(ofClass: String.self) { text, _ in use(text) }
        }
    }
}
