import AVFoundation

enum VoiceVolume: String, CaseIterable {
    case normal, loud, loudest

    static let key = "voiceVolume"

    static var chosen: VoiceVolume {
        UserDefaults.standard.string(forKey: key).flatMap(VoiceVolume.init) ?? .loud
    }

    fileprivate var gain: Float {
        switch self {
        case .normal: 1
        case .loud: 2.5
        case .loudest: 5
        }
    }
}

enum VoiceSpeed: String, CaseIterable {
    case slow, normal, fast

    static var chosen: VoiceSpeed {
        UserDefaults.standard.string(forKey: "voiceSpeed").flatMap(VoiceSpeed.init) ?? .normal
    }

    fileprivate var rate: Float {
        switch self {
        case .slow: AVSpeechUtteranceDefaultSpeechRate * 0.88
        case .normal: AVSpeechUtteranceDefaultSpeechRate
        case .fast: AVSpeechUtteranceDefaultSpeechRate * 1.12
        }
    }
}

/// A voice of the phone that the rider can choose.
struct VoiceOption: Identifiable {
    let id: String
    let name: String
    /// Not one of the small ones that every phone brings.
    let isGood: Bool
}

/// Speaks over the music, which goes down meanwhile and comes back afterwards.
final class Voice: NSObject, @unchecked Sendable {
    private enum Item {
        case beep
        case words(Spoken, delay: TimeInterval)
    }

    /// Everything happens here: starting an audio session can take a while.
    private let queue = DispatchQueue(label: "voice", qos: .userInitiated)
    private var synthesizer = AVSpeechSynthesizer()
    private let language: String
    /// By language, each looked for once. The best one comes first.
    private var voices: [String: [AVSpeechSynthesisVoice]] = [:]
    private var waiting: [Item] = []
    private var player: AVAudioPlayer?
    private var utterance: AVSpeechUtterance?
    private var isBusy = false
    /// Rendering that gave nothing. After two in a row the voice is as iOS makes it for a while.
    private var failures = 0
    private var rendersFrom: UInt64 = 0
    /// For a beep that cannot wait for the end of a sentence.
    private var overPlayer: AVAudioPlayer?
    /// Counts everything that happens, to know what came in the meantime.
    private var moment = 0
    private var isActive = false

    init(language: String) {
        self.language = language
        super.init()
        synthesizer.delegate = self
        NotificationCenter.default.addObserver(
            forName: AVSpeechSynthesizer.availableVoicesDidChangeNotification, object: nil,
            queue: nil
        ) { [weak self] _ in
            guard let self else { return }
            queue.async { self.voices = [:] }
        }
        NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification, object: nil, queue: nil
        ) { [weak self] note in
            let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            guard let self, kind == AVAudioSession.InterruptionType.began.rawValue else { return }
            queue.async {
                // What a phone call cuts short would keep all that comes after waiting.
                self.silence()
                self.isActive = false
            }
        }
        NotificationCenter.default.addObserver(
            forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: nil
        ) { [weak self] _ in
            guard let self else { return }
            queue.async {
                // Everything that makes sound is dead by now.
                self.silence()
                self.isActive = false
                self.synthesizer = AVSpeechSynthesizer()
                self.synthesizer.delegate = self
                self.log("starts again, iOS lost its sound")
            }
        }
    }

    func speak(_ parts: [Spoken]) {
        queue.async { [self] in
            for (index, part) in parts.enumerated() {
                // Bluetooth helmets swallow the first moment of a sound.
                waiting.append(.words(part, delay: index == 0 ? 0.25 : 0))
            }
            start()
        }
    }

    func beep() {
        queue.async { [self] in
            if isBusy {
                overPlayer = try? AVAudioPlayer(data: Sound.beep.wav)
                overPlayer?.play()
            } else {
                waiting.insert(.beep, at: 0)
                start()
            }
        }
    }

    // MARK: One after another

    private func start() {
        guard !isBusy else { return }
        guard activate() else { return waiting.removeAll() }
        next()
    }

    private func next() {
        guard !waiting.isEmpty else { return releaseSoon(after: 0.3) }
        switch waiting.removeFirst() {
        case .beep:
            if !play(.beep) { ended() }
        case .words(let words, let delay):
            if VoiceVolume.chosen.gain > 1, Clock.nowMs >= rendersFrom {
                render(words, delay: delay)
            } else {
                say(words, delay: delay)
            }
        }
    }

    private func ended() {
        isBusy = false
        player = nil
        utterance = nil
        moment += 1
        next()
    }

    private func silence() {
        waiting.removeAll()
        player?.stop()
        player = nil
        overPlayer = nil
        utterance = nil
        isBusy = false
        moment += 1
        synthesizer.stopSpeaking(at: .immediate)
    }

    /// A sound whose end iOS never tells must not keep the rest waiting, nor the music low.
    private func expectEnd(within seconds: TimeInterval) {
        isBusy = true
        moment += 1
        let now = moment
        queue.asyncAfter(deadline: .now() + seconds) { [self] in
            guard moment == now else { return }
            log("the end of a sound never came")
            ended()
        }
    }

    private func say(_ words: Spoken, delay: TimeInterval) {
        let utterance = utterance(of: words)
        utterance.preUtteranceDelay = delay
        self.utterance = utterance
        expectEnd(within: 4 + 0.12 * Double(words.text.count))
        synthesizer.speak(utterance)
    }

    /// A new one each time: the synthesizer takes none twice.
    private func utterance(of words: Spoken) -> AVSpeechUtterance {
        let utterance = AVSpeechUtterance(string: words.text)
        utterance.voice = voice(for: words.language ?? language)
        utterance.rate = VoiceSpeed.chosen.rate
        return utterance
    }

    private func play(_ sound: Sound) -> Bool {
        guard let player = try? AVAudioPlayer(data: sound.wav) else { return false }
        player.delegate = self
        self.player = player
        expectEnd(within: player.duration + 1)
        return player.play()
    }

    /// Has the words written instead of spoken, to play them louder than iOS would.
    private func render(_ words: Spoken, delay: TimeInterval) {
        let rendering = Rendering(words: words, delay: delay)
        moment += 1
        let start = moment
        isBusy = true
        synthesizer.write(utterance(of: words)) { [weak self] buffer in
            guard let self else { return }
            let piece = Sound(buffer)
            queue.async {
                guard self.moment == start + rendering.pieces else { return }
                if piece.samples.isEmpty {
                    // The end, unless nothing has come yet.
                    if rendering.pieces > 0 { self.finish(rendering) }
                    return
                }
                rendering.add(piece)
                self.moment += 1
                self.finish(rendering, unlessMoreIn: 1)
            }
        }
        finish(rendering, unlessMoreIn: 3)
    }

    private func finish(_ rendering: Rendering, unlessMoreIn seconds: TimeInterval) {
        let now = moment
        queue.asyncAfter(deadline: .now() + seconds) { [self] in
            if moment == now { finish(rendering) }
        }
    }

    private func finish(_ rendering: Rendering) {
        moment += 1
        let sound = rendering.sound.louder(by: VoiceVolume.chosen.gain)
        if rendering.pieces > 0, play(sound.after(seconds: rendering.delay)) {
            failures = 0
            return
        }
        failures += 1
        if failures == 2 {
            failures = 0
            rendersFrom = Clock.nowMs + 300_000
        }
        log("not rendered, so spoken as it is")
        synthesizer.stopSpeaking(at: .immediate)
        say(rendering.words, delay: rendering.delay)
    }

    // MARK: The audio session

    private func activate() -> Bool {
        let session = AVAudioSession.sharedInstance()
        do {
            // Every time, because a phone call takes the session away without a word.
            // Music goes down. A podcast stops meanwhile: two people talking are not understood.
            try session.setCategory(
                .playback, mode: .voicePrompt,
                options: [.duckOthers, .interruptSpokenAudioAndMixWithOthers])
            try session.setActive(true)
            isActive = true
            let output = session.currentRoute.outputs.first?.portType.rawValue ?? "nothing"
            log("to \(output), volume \(Int(session.outputVolume * 100)) %")
        } catch {
            isActive = false
            log("no sound now: \(error.localizedDescription)")
        }
        return isActive
    }

    private func releaseSoon(after seconds: TimeInterval) {
        moment += 1
        let now = moment
        queue.asyncAfter(deadline: .now() + seconds) { [self] in
            guard isActive, !isBusy, moment == now else { return }
            if let overPlayer, overPlayer.isPlaying {
                return releaseSoon(after: overPlayer.duration - overPlayer.currentTime + 0.1)
            }
            do {
                try AVAudioSession.sharedInstance().setActive(
                    false, options: .notifyOthersOnDeactivation)
                isActive = false
            } catch {
                log("sound not given back: \(error.localizedDescription)")
                releaseSoon(after: 1)
            }
        }
    }

    private func voice(for language: String) -> AVSpeechSynthesisVoice? {
        let known = voices[language] ?? Self.voices(language: language)
        voices[language] = known
        let chosen = UserDefaults.standard.string(forKey: "voice")
        return known.first { $0.identifier == chosen } ?? known.first
            ?? AVSpeechSynthesisVoice(language: language)
    }

    /// The best first, for the settings.
    static func options(language: String) -> [VoiceOption] {
        voices(language: language).map { voice in
            let region = Locale(identifier: voice.language).region
            let place = region.flatMap { Locale.current.localizedString(forRegionCode: $0.identifier) }
            return VoiceOption(
                id: voice.identifier, name: [voice.name, place].compactMap { $0 }.joined(separator: " · "),
                isGood: voice.quality != .default)
        }
    }

    private static func voices(language: String) -> [AVSpeechSynthesisVoice] {
        let accent =
            Locale.preferredLanguages.first { $0.hasPrefix(language) }
            ?? AVSpeechSynthesisVoice(language: language)?.language
        // A better recording matters more than the accent. The robots of Eloquence go last.
        func score(_ voice: AVSpeechSynthesisVoice) -> Int {
            voice.quality.rawValue * 10 + (voice.language == accent ? 1 : 0)
                - (voice.identifier.contains("eloquence") ? 100 : 0)
        }
        return AVSpeechSynthesisVoice.speechVoices()
            .filter { $0.language.hasPrefix(language) && !$0.voiceTraits.contains(.isNoveltyVoice) }
            .sorted { score($0) > score($1) }
    }

    private func log(_ text: String) {
        LogFile.shared.add("voice", text)
    }
}

/// What has arrived so far of a sentence. Used on the voice's queue only.
private final class Rendering: @unchecked Sendable {
    let words: Spoken
    let delay: TimeInterval
    private(set) var sound = Sound()
    private(set) var pieces = 0

    init(words: Spoken, delay: TimeInterval) {
        self.words = words
        self.delay = delay
    }

    func add(_ piece: Sound) {
        sound.rate = piece.rate
        sound.samples += piece.samples
        pieces += 1
    }
}

extension Voice: AVSpeechSynthesizerDelegate, AVAudioPlayerDelegate {
    // Also called for what is only rendered, which is not the one kept.
    func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance
    ) {
        spoken(utterance)
    }

    func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance
    ) {
        spoken(utterance)
    }

    private func spoken(_ utterance: AVSpeechUtterance) {
        let finished = ObjectIdentifier(utterance)
        queue.async { [self] in
            if self.utterance.map(ObjectIdentifier.init) == finished { ended() }
        }
    }

    func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully: Bool) {
        let finished = ObjectIdentifier(player)
        queue.async { [self] in
            if self.player.map(ObjectIdentifier.init) == finished { ended() }
        }
    }
}
