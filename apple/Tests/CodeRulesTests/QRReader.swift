import Foundation

/// Reads the text of a QR code from its modules (`modules[y][x]`, dark is
/// `true`), following ISO/IEC 18004 in plain Swift.
///
/// It is written apart from `qrModules`, which makes the codes, and the
/// tests read codes back with it rather than Core Image's detector, which
/// finds nothing on a Mac without a GPU, such as a CI virtual machine. It reads clean modules only: no error correction, and only the level-M
/// codes `qrModules` makes. Anything else reads as `nil`.
func qrText(of modules: [[Bool]]) -> String? {
    let size = modules.count
    guard size >= 21, (size - 17) % 4 == 0, modules.allSatisfy({ $0.count == size }) else {
        return nil
    }
    let version = (size - 17) / 4
    guard version <= 40 else { return nil }
    let dark = { (x: Int, y: Int) in modules[y][x] }

    // Format information, beside the top-left finder pattern.
    var format = 0
    for i in 0..<6 { format |= (dark(8, i) ? 1 : 0) << i }
    format |= (dark(8, 7) ? 1 : 0) << 6
    format |= (dark(8, 8) ? 1 : 0) << 7
    format |= (dark(7, 8) ? 1 : 0) << 8
    for i in 9..<15 { format |= (dark(14 - i, 8) ? 1 : 0) << i }
    format ^= 0x5412
    let header = format >> 10
    var remainder = header
    for _ in 0..<10 { remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537) }
    guard (header << 10 | remainder) == format, header >> 3 == 0 /* level M */ else { return nil }
    let mask = header & 7

    // Modules that carry no data.
    var function = [[Bool]](repeating: [Bool](repeating: false, count: size), count: size)
    func mark(_ left: Int, _ top: Int, _ width: Int, _ height: Int) {
        for y in top..<top + height { for x in left..<left + width { function[y][x] = true } }
    }
    mark(0, 0, 9, 9)
    mark(size - 8, 0, 8, 9)
    mark(0, size - 8, 9, 8)
    mark(6, 0, 1, size)
    mark(0, 6, size, 1)
    var alignment: [Int] = []
    if version > 1 {
        let count = version / 7 + 2
        let step = version == 32 ? 26 : (version * 4 + count * 2 + 1) / (count * 2 - 2) * 2
        alignment = [6] + (0..<count - 1).map { size - 7 - $0 * step }.reversed()
    }
    for (i, ay) in alignment.enumerated() {
        for (j, ax) in alignment.enumerated() {
            let corner = (i == 0 && j == 0) || (i == 0 && j == alignment.count - 1)
                || (i == alignment.count - 1 && j == 0)
            if !corner { mark(ax - 2, ay - 2, 5, 5) }
        }
    }
    if version >= 7 {
        mark(size - 11, 0, 3, 6)
        mark(0, size - 11, 6, 3)
    }

    // The codewords, in the zigzag they are placed in, with the mask undone.
    let masked: (Int, Int) -> Bool = { x, y in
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
    }
    var bits: [Bool] = []
    var right = size - 1
    while right >= 1 {
        if right == 6 { right = 5 }
        let upward = (right + 1) & 2 == 0
        for vertical in 0..<size {
            let y = upward ? size - 1 - vertical : vertical
            for x in [right, right - 1] where !function[y][x] {
                bits.append(dark(x, y) != masked(x, y))
            }
        }
        right -= 2
    }
    var raw = (16 * version + 128) * version + 64
    if version >= 2 {
        let count = version / 7 + 2
        raw -= (25 * count - 10) * count - 55
        if version >= 7 { raw -= 36 }
    }
    let total = raw / 8
    guard bits.count >= total * 8 else { return nil }
    let codewords = (0..<total).map { i in
        (0..<8).reduce(0) { $0 << 1 | (bits[i * 8 + $1] ? 1 : 0) }
    }

    // The data codewords, interleaved across the blocks of level M.
    let blocks = [
        1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16,
        17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
    ][version - 1]
    let correction = [
        10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26,
        26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    ][version - 1]
    let short = blocks - total % blocks
    let shortData = total / blocks - correction
    var data = [[Int]](repeating: [], count: blocks)
    var next = 0
    for i in 0...shortData {
        for block in 0..<blocks where i < shortData || block >= short {
            data[block].append(codewords[next])
            next += 1
        }
    }
    let stream = data.flatMap { $0 }.flatMap { byte in (0..<8).map { byte >> (7 - $0) & 1 == 1 } }

    // The segments.
    var position = 0
    func read(_ count: Int) -> Int? {
        guard position + count <= stream.count else { return nil }
        defer { position += count }
        return stream[position..<position + count].reduce(0) { $0 << 1 | ($1 ? 1 : 0) }
    }
    let band = version <= 9 ? 0 : version <= 26 ? 1 : 2
    let alphanumerics = Array("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:".utf8)
    var bytes: [UInt8] = []
    while let mode = read(4), mode != 0 {
        switch mode {
        case 1:  // numeric
            guard var count = read([10, 12, 14][band]) else { return nil }
            while count > 0 {
                let digits = min(count, 3)
                guard let value = read([0, 4, 7, 10][digits]) else { return nil }
                bytes += Array(String(value).leftPadded(to: digits).utf8)
                count -= digits
            }
        case 2:  // alphanumeric
            guard var count = read([9, 11, 13][band]) else { return nil }
            while count > 1 {
                guard let pair = read(11), pair / 45 < 45 else { return nil }
                bytes += [alphanumerics[pair / 45], alphanumerics[pair % 45]]
                count -= 2
            }
            if count == 1 {
                guard let single = read(6), single < 45 else { return nil }
                bytes.append(alphanumerics[single])
            }
        case 4:  // bytes
            guard let count = read([8, 16, 16][band]) else { return nil }
            for _ in 0..<count {
                guard let byte = read(8) else { return nil }
                bytes.append(UInt8(byte))
            }
        default:
            return nil
        }
    }
    return String(bytes: bytes, encoding: .utf8)
}

extension String {
    fileprivate func leftPadded(to length: Int) -> String {
        String(repeating: "0", count: max(0, length - count)) + self
    }
}
