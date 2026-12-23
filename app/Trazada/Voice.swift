import AVFoundation

/// Speaks over the music, which goes down meanwhile and comes back afterwards.
final class Voice: NSObject, AVSpeechSynthesizerDelegate, @unchecked Sendable {
    /// Everything happens here: starting an audio session can take a while.
    private let queue = DispatchQueue(label: "voice", qos: .userInitiated)
    private let synthesizer = AVSpeechSynthesizer()
    private let language: String
    /// By language, each looked for once.
    private var voices: [String: AVSpeechSynthesisVoice?] = [:]
    private lazy var chimePlayer = try? AVAudioPlayer(data: Self.chimeSound())
    private var isActive = false
    /// Counts what was said, so that only the end of the last one gives the music back.
    private var turn = 0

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
                self.synthesizer.stopSpeaking(at: .immediate)
                self.isActive = false
            }
        }
    }

    func speak(_ parts: [Spoken]) {
        queue.async { [self] in
            guard activate() else { return }
            if synthesizer.isPaused { synthesizer.stopSpeaking(at: .immediate) }
            for (index, part) in parts.enumerated() {
                let utterance = AVSpeechUtterance(string: part.text)
                utterance.voice = voice(for: part.language ?? language)
                // Bluetooth helmets swallow the first moment of a sound.
                utterance.preUtteranceDelay = index == 0 ? 0.2 : 0
                synthesizer.speak(utterance)
            }
        }
    }

    func chime() {
        queue.async { [self] in
            guard let chimePlayer, activate() else { return }
            chimePlayer.currentTime = 0
            chimePlayer.play()
            releaseSoon(after: chimePlayer.duration + 0.2)
        }
    }

    func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance
    ) {
        ended()
    }

    func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance
    ) {
        ended()
    }

    private func ended() {
        queue.async { [self] in releaseSoon(after: 0.3) }
    }

    private func activate() -> Bool {
        turn += 1
        let session = AVAudioSession.sharedInstance()
        do {
            // Every time, because a phone call takes the session away without a word.
            try session.setCategory(.playback, mode: .voicePrompt, options: .duckOthers)
            try session.setActive(true)
            isActive = true
        } catch {
            isActive = false
            LogFile.shared.add("voice", "no sound now: \(error.localizedDescription)")
        }
        return isActive
    }

    private func releaseSoon(after seconds: TimeInterval) {
        let turn = turn
        queue.asyncAfter(deadline: .now() + seconds) { [self] in
            guard isActive, !synthesizer.isSpeaking, turn == self.turn else { return }
            do {
                try AVAudioSession.sharedInstance().setActive(
                    false, options: .notifyOthersOnDeactivation)
                isActive = false
            } catch {
                LogFile.shared.add("voice", "sound not given back: \(error.localizedDescription)")
                releaseSoon(after: 1)
            }
        }
    }

    private func voice(for language: String) -> AVSpeechSynthesisVoice? {
        if let known = voices[language] { return known }
        let voice = Self.bestVoice(for: language)
        voices[language] = voice
        return voice
    }

    private static func bestVoice(for language: String) -> AVSpeechSynthesisVoice? {
        let region = Locale.preferredLanguages.first { $0.hasPrefix(language) }
        let usual = ["es": "es-ES", "en": "en-GB"][language] ?? language
        let voices = AVSpeechSynthesisVoice.speechVoices().filter {
            $0.language.hasPrefix(language) && !$0.voiceTraits.contains(.isNoveltyVoice)
        }
        // A better recording matters more than the accent.
        let best = voices.max { score($0) < score($1) }
        func score(_ voice: AVSpeechSynthesisVoice) -> Int {
            voice.quality.rawValue * 10 + (voice.language == region ? 2 : 0)
                + (voice.language == usual ? 1 : 0)
        }
        LogFile.shared.add("voice", "\(best?.identifier ?? "none") for \(language)")
        return best ?? AVSpeechSynthesisVoice(language: usual)
    }

    /// Two short rising notes, as a WAV file. The silence before them is for Bluetooth helmets,
    /// which swallow the first moment of a sound.
    private static func chimeSound() -> Data {
        let rate = 22_050
        var samples = [Int16](repeating: 0, count: rate / 4)
        for note in [988.0, 1319.0] {
            let count = rate * 14 / 100
            for i in 0..<count {
                let fade = min(1, Double(i) / 200) * pow(1 - Double(i) / Double(count), 1.5)
                samples.append(Int16(24_000 * fade * sin(2 * .pi * note * Double(i) / Double(rate))))
            }
        }
        var wav = Data()
        func add<T: FixedWidthInteger>(_ value: T) {
            withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) }
        }
        let size = UInt32(samples.count * 2)
        wav.append(contentsOf: "RIFF".utf8)
        add(36 + size)
        wav.append(contentsOf: "WAVEfmt ".utf8)
        add(UInt32(16))
        add(UInt16(1))
        add(UInt16(1))
        add(UInt32(rate))
        add(UInt32(rate * 2))
        add(UInt16(2))
        add(UInt16(16))
        wav.append(contentsOf: "data".utf8)
        add(size)
        for sample in samples { add(sample) }
        return wav
    }
}
