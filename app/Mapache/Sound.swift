import AVFoundation

/// A piece of sound in memory, one channel.
struct Sound {
    var samples: [Float] = []
    var rate = 22_050.0

    init() {}

    /// Copies what the synthesizer hands over, which it uses again for the next piece.
    init(_ buffer: AVAudioBuffer) {
        guard let buffer = buffer as? AVAudioPCMBuffer else { return }
        let count = Int(buffer.frameLength)
        let step = buffer.stride
        rate = buffer.format.sampleRate
        if let floats = buffer.floatChannelData {
            samples = (0..<count).map { floats[0][$0 * step] }
        } else if let numbers = buffer.int16ChannelData {
            samples = (0..<count).map { Float(numbers[0][$0 * step]) / 32_768 }
        } else if let numbers = buffer.int32ChannelData {
            samples = (0..<count).map { Float(numbers[0][$0 * step]) / 2_147_483_648 }
        }
    }

    /// The warning near a camera: two alternating notes, long and full enough to hear at speed.
    static let beep: Sound = {
        var sound = Sound()
        sound.samples = silence(seconds: 0.35, rate: sound.rate)
        for note in [1480.0, 1976, 1480, 1976] {
            let count = Int(sound.rate * 0.17)
            for i in 0..<count {
                let edge = min(1, Double(min(i, count - i)) / 100)
                let wave = sin(2 * .pi * note * Double(i) / sound.rate)
                sound.samples.append(Float(edge * tanh(2.5 * wave)))
            }
            sound.samples += silence(seconds: 0.05, rate: sound.rate)
        }
        return sound
    }()

    /// Speech has short peaks and a lot of quiet between them. Lifting it and rounding off the peaks
    /// makes it much louder than the volume alone can.
    func louder(by gain: Float) -> Sound {
        var sound = self
        // Wind covers the deepest notes and helmets cannot play them.
        let keep = Float(exp(-2 * .pi * 200 / rate))
        var (before, low) = (Float(0), Float(0))
        for (index, sample) in samples.enumerated() {
            low = keep * (low + sample - before)
            before = sample
            sound.samples[index] = low
        }
        let peak = max(sound.samples.map(abs).max() ?? 0, 0.05)
        for index in sound.samples.indices {
            let lifted = sound.samples[index] / peak * gain
            let over = max(abs(lifted) - 0.6, 0)
            sound.samples[index] =
                over > 0 ? (0.6 + 0.38 * tanh(over / 0.38)) * (lifted < 0 ? -1 : 1) : lifted
        }
        return sound
    }

    func after(seconds: Double) -> Sound {
        var sound = self
        sound.samples = Self.silence(seconds: seconds, rate: rate) + samples
        return sound
    }

    private static func silence(seconds: Double, rate: Double) -> [Float] {
        Array(repeating: 0, count: Int(seconds * rate))
    }

    /// As a file that any player takes.
    var wav: Data {
        var data = Data(capacity: 44 + samples.count * 2)
        func add<T: FixedWidthInteger>(_ value: T) {
            withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
        }
        let size = UInt32(samples.count * 2)
        data.append(contentsOf: "RIFF".utf8)
        add(36 + size)
        data.append(contentsOf: "WAVEfmt ".utf8)
        add(UInt32(16))
        add(UInt16(1))
        add(UInt16(1))
        add(UInt32(rate))
        add(UInt32(rate) * 2)
        add(UInt16(2))
        add(UInt16(16))
        data.append(contentsOf: "data".utf8)
        add(size)
        for sample in samples { add(Int16(max(-1, min(1, sample)) * 32_767)) }
        return data
    }
}
