/// The modules of a QR code that holds `text`: rows of them, true where one
/// is dark, without the quiet zone a scanner wants around them. Empty if the
/// text does not fit in a code.
///
/// The code holds the text's UTF-8 bytes in byte mode, at error-correction
/// level M, in the smallest version that fits, with the mask ISO/IEC 18004
/// scores best. It is worked out here in plain Swift rather than drawn by
/// Core Image, which draws nothing on a Mac without a GPU.
public func qrModules(of text: String) -> [[Bool]] {
    let bytes = Array(text.utf8)
    guard
        let version = (1...40).first(where: { version in
            4 + (version <= 9 ? 8 : 16) + 8 * bytes.count <= 8 * dataCodewords(version)
        })
    else { return [] }
    var code = QRCode(version: version)
    code.place(code.withCorrection(code.data(bytes)))
    code.applyBestMask()
    return code.modules
}

/// Level M's error-correction blocks and codewords per block, by version.
private let blockCounts = [
    1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16,
    17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
]
private let correctionPerBlock = [
    10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26,
    26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
]

/// The modules of a version that carry codewords, not patterns or format.
private func codewordModules(_ version: Int) -> Int {
    var count = (16 * version + 128) * version + 64
    if version >= 2 {
        let alignments = version / 7 + 2
        count -= (25 * alignments - 10) * alignments - 55
        if version >= 7 { count -= 36 }
    }
    return count
}

private func dataCodewords(_ version: Int) -> Int {
    codewordModules(version) / 8 - correctionPerBlock[version - 1] * blockCounts[version - 1]
}

private struct QRCode {
    let version: Int
    let size: Int
    var modules: [[Bool]]
    /// Finder, timing and alignment patterns, format and version information.
    var function: [[Bool]]

    init(version: Int) {
        self.version = version
        size = 17 + 4 * version
        modules = Array(repeating: Array(repeating: false, count: size), count: size)
        function = modules
        for i in 0..<size {
            setFunction(6, i, i % 2 == 0)
            setFunction(i, 6, i % 2 == 0)
        }
        for (x, y) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            for dy in -4...4 {
                for dx in -4...4 where (0..<size).contains(x + dx) && (0..<size).contains(y + dy) {
                    let ring = max(abs(dx), abs(dy))
                    setFunction(x + dx, y + dy, ring != 2 && ring != 4)
                }
            }
        }
        let centres = alignmentCentres
        for (i, y) in centres.enumerated() {
            for (j, x) in centres.enumerated() {
                let last = centres.count - 1
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) { continue }
                for dy in -2...2 {
                    for dx in -2...2 { setFunction(x + dx, y + dy, max(abs(dx), abs(dy)) != 1) }
                }
            }
        }
        drawFormat(mask: 0)
        if version >= 7 {
            var remainder = version
            for _ in 0..<12 { remainder = (remainder << 1) ^ ((remainder >> 11) * 0x1F25) }
            let bits = version << 12 | remainder
            for i in 0..<18 {
                let (a, b) = (size - 11 + i % 3, i / 3)
                setFunction(a, b, bits >> i & 1 == 1)
                setFunction(b, a, bits >> i & 1 == 1)
            }
        }
    }

    private var alignmentCentres: [Int] {
        guard version > 1 else { return [] }
        let count = version / 7 + 2
        let step = version == 32 ? 26 : (version * 4 + count * 2 + 1) / (count * 2 - 2) * 2
        return [6] + (0..<count - 1).map { size - 7 - $0 * step }.reversed()
    }

    private mutating func setFunction(_ x: Int, _ y: Int, _ dark: Bool) {
        modules[y][x] = dark
        function[y][x] = true
    }

    private mutating func drawFormat(mask: Int) {
        let data = mask  // level M's bits are 00
        var remainder = data
        for _ in 0..<10 { remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537) }
        let bits = (data << 10 | remainder) ^ 0x5412
        let bit = { (i: Int) in bits >> i & 1 == 1 }
        for i in 0..<6 { setFunction(8, i, bit(i)) }
        setFunction(8, 7, bit(6))
        setFunction(8, 8, bit(7))
        setFunction(7, 8, bit(8))
        for i in 9..<15 { setFunction(14 - i, 8, bit(i)) }
        for i in 0..<8 { setFunction(size - 1 - i, 8, bit(i)) }
        for i in 8..<15 { setFunction(8, size - 15 + i, bit(i)) }
        setFunction(8, size - 8, true)
    }

    /// The data codewords: a byte-mode segment, the terminator, then padding.
    func data(_ bytes: [UInt8]) -> [UInt8] {
        let capacity = 8 * dataCodewords(version)
        var bits: [Bool] = []
        func append(_ value: Int, _ count: Int) {
            for i in (0..<count).reversed() { bits.append(value >> i & 1 == 1) }
        }
        append(0b0100, 4)
        append(bytes.count, version <= 9 ? 8 : 16)
        for byte in bytes { append(Int(byte), 8) }
        append(0, min(4, capacity - bits.count))
        append(0, (8 - bits.count % 8) % 8)
        var codewords = stride(from: 0, to: bits.count, by: 8).map { start in
            bits[start..<start + 8].reduce(UInt8(0)) { $0 << 1 | ($1 ? 1 : 0) }
        }
        var pad: UInt8 = 0xEC
        while codewords.count < capacity / 8 {
            codewords.append(pad)
            pad ^= 0xEC ^ 0x11
        }
        return codewords
    }

    /// The data split into blocks, each followed by its Reed–Solomon
    /// codewords, interleaved as they are placed.
    func withCorrection(_ data: [UInt8]) -> [UInt8] {
        let blocks = blockCounts[version - 1]
        let correction = correctionPerBlock[version - 1]
        let total = codewordModules(version) / 8
        let short = blocks - total % blocks
        let shortLength = total / blocks
        let divisor = reedSolomonDivisor(degree: correction)
        var start = 0
        let split = (0..<blocks).map { i -> [UInt8] in
            let length = shortLength - correction + (i < short ? 0 : 1)
            let block = Array(data[start..<start + length])
            start += length
            return block
        }
        var result: [UInt8] = []
        result.reserveCapacity(total)
        for i in 0...(shortLength - correction) {
            for block in split where i < block.count { result.append(block[i]) }
        }
        let remainders = split.map { reedSolomonRemainder($0, divisor) }
        for i in 0..<correction {
            for remainder in remainders { result.append(remainder[i]) }
        }
        return result
    }

    /// The codewords, two columns at a time from the right, zigzagging up and down.
    mutating func place(_ codewords: [UInt8]) {
        var i = 0
        var right = size - 1
        while right >= 1 {
            if right == 6 { right = 5 }
            let upward = (right + 1) & 2 == 0
            for vertical in 0..<size {
                let y = upward ? size - 1 - vertical : vertical
                for x in [right, right - 1] where !function[y][x] && i < codewords.count * 8 {
                    modules[y][x] = codewords[i >> 3] >> (7 - i & 7) & 1 == 1
                    i += 1
                }
            }
            right -= 2
        }
    }

    mutating func applyBestMask() {
        var best = 0
        var lowest = Int.max
        for mask in 0..<8 {
            applyMask(mask)
            drawFormat(mask: mask)
            let score = penalty()
            if score < lowest {
                best = mask
                lowest = score
            }
            applyMask(mask)
        }
        applyMask(best)
        drawFormat(mask: best)
    }

    private mutating func applyMask(_ mask: Int) {
        for y in 0..<size {
            for x in 0..<size where !function[y][x] {
                let invert =
                    switch mask {
                    case 0: (x + y) % 2 == 0
                    case 1: y % 2 == 0
                    case 2: x % 3 == 0
                    case 3: (x + y) % 3 == 0
                    case 4: (x / 3 + y / 2) % 2 == 0
                    case 5: x * y % 2 + x * y % 3 == 0
                    case 6: (x * y % 2 + x * y % 3) % 2 == 0
                    default: ((x + y) % 2 + x * y % 3) % 2 == 0
                    }
                if invert { modules[y][x].toggle() }
            }
        }
    }

    /// The penalty score of ISO/IEC 18004 §7.8.3: runs of a colour, 2×2
    /// blocks, finder-like patterns and the balance of dark and light.
    private func penalty() -> Int {
        var score = 0
        for line in 0..<size {
            score += linePenalty { modules[line][$0] }
            score += linePenalty { modules[$0][line] }
        }
        for y in 0..<size - 1 {
            for x in 0..<size - 1 {
                let dark = modules[y][x]
                if dark == modules[y][x + 1] && dark == modules[y + 1][x] && dark == modules[y + 1][x + 1] {
                    score += 3
                }
            }
        }
        let dark = modules.reduce(0) { $0 + $1.reduce(0) { $0 + ($1 ? 1 : 0) } }
        let total = size * size
        score += ((abs(dark * 20 - total * 10) + total - 1) / total - 1) * 10
        return score
    }

    private func linePenalty(_ dark: (Int) -> Bool) -> Int {
        var score = 0
        var runDark = false
        var run = 0
        var history = [Int](repeating: 0, count: 7)
        func record(_ length: Int) {
            // The light quiet zone before the line counts with its first run.
            let length = history[0] == 0 ? length + size : length
            history.removeLast()
            history.insert(length, at: 0)
        }
        func finderLike() -> Int {
            let n = history[1]
            let core = n > 0 && history[2] == n && history[3] == n * 3 && history[4] == n && history[5] == n
            return (core && history[0] >= n * 4 && history[6] >= n ? 1 : 0)
                + (core && history[6] >= n * 4 && history[0] >= n ? 1 : 0)
        }
        for i in 0..<size {
            if dark(i) == runDark {
                run += 1
                if run == 5 { score += 3 } else if run > 5 { score += 1 }
            } else {
                record(run)
                if !runDark { score += finderLike() * 40 }
                runDark = dark(i)
                run = 1
            }
        }
        // And the quiet zone after it.
        if runDark {
            record(run)
            run = 0
        }
        record(run + size)
        return score + finderLike() * 40
    }
}

private func gfMultiply(_ x: UInt8, _ y: UInt8) -> UInt8 {
    var z = 0
    for i in (0..<8).reversed() {
        z = (z << 1) ^ ((z >> 7) * 0x11D)
        z ^= Int(y >> i & 1) * Int(x)
    }
    return UInt8(z)
}

private func reedSolomonDivisor(degree: Int) -> [UInt8] {
    var result = [UInt8](repeating: 0, count: degree)
    result[degree - 1] = 1
    var root: UInt8 = 1
    for _ in 0..<degree {
        for j in 0..<degree {
            result[j] = gfMultiply(result[j], root)
            if j + 1 < degree { result[j] ^= result[j + 1] }
        }
        root = gfMultiply(root, 2)
    }
    return result
}

private func reedSolomonRemainder(_ data: [UInt8], _ divisor: [UInt8]) -> [UInt8] {
    var result = [UInt8](repeating: 0, count: divisor.count)
    for byte in data {
        let factor = byte ^ result.removeFirst()
        result.append(0)
        for (i, coefficient) in divisor.enumerated() { result[i] ^= gfMultiply(coefficient, factor) }
    }
    return result
}
