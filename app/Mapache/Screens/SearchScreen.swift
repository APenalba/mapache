import SwiftUI
import UniformTypeIdentifiers

struct SearchScreen: View {
    enum Purpose {
        case go, home, work
        /// A link led to several places, which are found already.
        case several
    }

    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    let purpose: Purpose
    @State private var text = ""
    @State private var results: SearchResults?
    @State private var attempt = 0
    /// The search key asks for more than typing does.
    @State private var submitted = ""
    @State private var isTyping = true

    /// Another one of these is another search.
    private struct Question: Equatable {
        let text: String
        let attempt: Int
        let isOffline: Bool
    }

    var body: some View {
        NavigationStack {
            List {
                if query.isEmpty {
                    saved
                } else if let results, !hasFailed {
                    ForEach(results.places) { place in
                        PlaceRow(place: place) { choose(place) }
                    }
                }
            }
            .overlay { if !query.isEmpty { emptiness } }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
            .searchable(
                text: $text, isPresented: $isTyping,
                placement: .navigationBarDrawer(displayMode: .always),
                prompt: prompt)
            .onSubmit(of: .search) {
                submitted = query
                attempt += 1
            }
            .autocorrectionDisabled()
        }
        .onAppear {
            guard purpose == .several else { return }
            text = engine.searchResults().text
            isTyping = false
        }
        .task(id: question) { await search() }
        .onDisappear { engine.search("") }
        #if DEBUG
            .onAppear { if Demo.screen?.hasPrefix("search-") == true { text = Demo.query } }
        #endif
    }

    private var query: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var question: Question {
        Question(text: query, attempt: attempt, isOffline: engine.connection == .offline)
    }

    private var hasFailed: Bool { results.map { $0.failed && !$0.searching } ?? false }

    private var title: LocalizedStringKey {
        switch purpose {
        case .go: "Where to?"
        case .home: "Choose your home"
        case .work: "Choose your work"
        case .several: "Which of these?"
        }
    }

    /// The title gives way to the field, which then has to say what is asked for.
    private var prompt: LocalizedStringKey {
        switch purpose {
        case .go, .several: "Address, place or link"
        case .home: "Choose your home"
        case .work: "Choose your work"
        }
    }

    // MARK: Before typing

    @ViewBuilder private var saved: some View {
        if purpose == .go {
            if engine.places.home != nil || engine.places.work != nil {
                Section {
                    if let home = engine.places.home {
                        spot("Home", symbol: "house.fill", place: home)
                    }
                    if let work = engine.places.work {
                        spot("Work", symbol: "briefcase.fill", place: work)
                    }
                }
            }
            PlaceSection(
                title: "Favourites", symbol: "star.fill", places: engine.places.favourites,
                choose: choose
            ) { from, to in
                engine.places.favourites.move(fromOffsets: from, toOffset: to)
            }
        }
        PlaceSection(
            title: "Recent", symbol: "clock",
            places: purpose == .go ? engine.places.otherRecents : engine.places.recents,
            choose: choose)
        if purpose == .go {
            Section {
                HStack(spacing: 14) {
                    IconTile(symbol: "link")
                    Text("Paste a link from Google Maps, Apple Maps or Waze").font(.subheadline)
                    Spacer()
                    PasteButton(supportedContentTypes: [.url, .plainText], payloadAction: paste)
                        .labelStyle(.iconOnly)
                        .buttonBorderShape(.capsule)
                }
                .frame(minHeight: 56)
                NavigationLink { ShareHelp() } label: {
                    HStack(spacing: 14) {
                        IconTile(symbol: "square.and.arrow.up")
                        Text("Share straight from Google Maps").font(.subheadline)
                    }
                    .frame(minHeight: 56)
                }
            }
        }
    }

    private func spot(_ title: LocalizedStringKey, symbol: String, place: PlaceInfo) -> some View {
        Button { choose(place) } label: {
            HStack(spacing: 14) {
                IconTile(symbol: symbol)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline)
                    Text(place.address).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))
    }

    // MARK: While typing

    @ViewBuilder private var emptiness: some View {
        if hasFailed {
            let isOffline = engine.connection == .offline
            ContentUnavailableView {
                Label(
                    isOffline ? "No signal" : "No answer",
                    systemImage: isOffline ? "wifi.slash" : "wifi.exclamationmark")
            } description: {
                Text(
                    isOffline
                        ? "Mapache searches again as soon as it is back."
                        : "The search service does not answer right now.")
            } actions: {
                Button { attempt += 1 } label: {
                    Text("Try again").font(.headline).foregroundStyle(Color.onAccent)
                        .frame(minWidth: 160, minHeight: 52)
                }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(.capsule)
            }
        } else if let results, results.text == query, !results.searching, results.places.isEmpty {
            ContentUnavailableView.search(text: query)
        } else if results?.places.isEmpty ?? true {
            ProgressView()
        }
    }

    private func search() async {
        let text = query
        guard !text.isEmpty else {
            results = nil
            return engine.search("")
        }
        if Self.isLink(text) {
            engine.go(toLink: text)
            return dismiss()
        }
        // Where the last one failed there is nothing worth keeping on the screen.
        if hasFailed { results = nil }
        if submitted == text {
            engine.searchNow(text)
        } else {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            engine.search(text)
        }
        while !Task.isCancelled {
            let latest = engine.searchResults()
            if latest.text == text || !latest.places.isEmpty || latest.failed { results = latest }
            if !latest.searching, latest.text == text || latest.failed { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    private static func isLink(_ text: String) -> Bool {
        text.contains("://") || text.hasPrefix("geo:")
            || ["maps.app.goo.gl/", "maps.apple/", "maps.apple.com/", "waze.com/"].contains {
                text.hasPrefix($0)
            }
    }

    private func choose(_ place: PlaceInfo) {
        switch purpose {
        case .go, .several: engine.go(to: place)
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

/// An extension for the share sheet would use up one of the few identifiers of the signature.
/// A shortcut does the same.
private struct ShareHelp: View {
    @Environment(\.openURL) private var openURL

    var body: some View {
        List {
            Section {
                Step(1, "In Shortcuts, create a new shortcut and add the action \"Open link in Mapache\".")
                Step(2, "In the field of the link, choose Shortcut Input.")
                Step(3, "In its details, turn on Show in Share Sheet.")
            } footer: {
                Text("From then on: in Google Maps, Share, choose the shortcut, and the route starts.")
            }
            Section {
                Button("Open Shortcuts", systemImage: "arrow.up.forward.app") {
                    if let url = URL(string: "shortcuts://create-shortcut") { openURL(url) }
                }
                .frame(minHeight: 44)
            }
        }
        .navigationTitle("Share from Google Maps")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// One of some steps to follow.
struct Step: View {
    let number: Int
    let text: LocalizedStringKey

    init(_ number: Int, _ text: LocalizedStringKey) { (self.number, self.text) = (number, text) }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(number, format: .number)
                .font(.system(.subheadline, design: .rounded, weight: .bold))
                .foregroundStyle(Color.route)
                .frame(minWidth: 28, minHeight: 28)
                .background(Color.ink, in: .circle)
            Text(text)
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
    }
}
