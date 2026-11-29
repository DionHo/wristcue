import Foundation

/// Splitting frames into GATT values and joining them again (desktop/proto/src/fragment.rs).
/// Each value starts with one header byte: bit 7 = more pieces follow, bits 0–6 = index.
/// At the usual MTU every frame fits one value; this matters only on minimum-MTU links.
public enum Fragments {
    /// Largest frame accepted after joining.
    public static let maxMessage = 512

    public static func split(_ message: Data, limit: Int) -> [Data] {
        let bytes = [UInt8](message)
        let chunk = max(limit - 1, 1)
        var pieces: [[UInt8]] = stride(from: 0, to: bytes.count, by: chunk).map { Array(bytes[$0..<min($0 + chunk, bytes.count)]) }
        if pieces.isEmpty {
            pieces = [[]]
        }
        return pieces.enumerated().map { index, piece in
            let more: UInt8 = index < pieces.count - 1 ? 0x80 : 0
            return Data([more | UInt8(index & 0x7f)] + piece)
        }
    }
}

/// Joins values from the PC. An out-of-order piece drops the partial frame; the next frame
/// starts clean with index 0.
public struct Reassembler {
    private var buffer: [UInt8] = []
    private var next: UInt8 = 0

    public init() {}

    /// The complete frame once its last piece arrived, `nil` while pieces are missing or
    /// after a broken sequence.
    public mutating func push(_ value: Data) -> Data? {
        let bytes = [UInt8](value)
        guard let head = bytes.first else { return nil }
        let index = head & 0x7f
        if index == 0 {
            buffer.removeAll()
            next = 0
        }
        guard index == next, buffer.count + bytes.count - 1 <= Fragments.maxMessage else {
            buffer.removeAll()
            next = 0
            return nil
        }
        buffer.append(contentsOf: bytes.dropFirst())
        if head & 0x80 != 0 {
            next &+= 1
            return nil
        }
        next = 0
        defer { buffer.removeAll() }
        return Data(buffer)
    }
}
