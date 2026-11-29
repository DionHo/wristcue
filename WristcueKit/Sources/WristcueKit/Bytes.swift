import Foundation

/// Errors from decoding or checking frames. The watch shows them only in the diagnostics.
public enum ProtocolError: Error, Equatable {
    case empty
    case version(UInt8)
    case unexpectedKind(UInt8)
    case length
    case nameTooLong
    /// The revealed key does not match the PC's commitment: someone changed it in transit.
    case commitMismatch
    /// The peer sent a low-order public key.
    case weakKey
    case badMAC
    case notReady
}

/// A cursor over a frame that fails cleanly on short input. Works on a byte array so that
/// slicing never trips over `Data` indices.
struct ByteReader {
    private let bytes: [UInt8]
    private var offset = 0

    init(_ data: Data) {
        bytes = [UInt8](data)
    }

    var isAtEnd: Bool { offset == bytes.count }

    mutating func take(_ count: Int) throws -> Data {
        guard count >= 0, offset + count <= bytes.count else { throw ProtocolError.length }
        defer { offset += count }
        return Data(bytes[offset..<(offset + count)])
    }

    mutating func u8() throws -> UInt8 {
        try take(1).first!
    }

    mutating func u16() throws -> UInt16 {
        let b = [UInt8](try take(2))
        return UInt16(b[0]) | UInt16(b[1]) << 8
    }

    mutating func name() throws -> String {
        let length = Int(try u8())
        guard length <= WristcueProtocol.maxNameLength else { throw ProtocolError.nameTooLong }
        return String(decoding: try take(length), as: UTF8.self)
    }

    func end() throws {
        guard isAtEnd else { throw ProtocolError.length }
    }
}

extension Data {
    mutating func append(le value: UInt16) {
        append(UInt8(value & 0xff))
        append(UInt8(value >> 8))
    }

    mutating func append(le value: UInt32) {
        for shift in stride(from: 0, to: 32, by: 8) {
            append(UInt8((value >> UInt32(shift)) & 0xff))
        }
    }

    /// A name field: one length byte and at most 40 bytes of UTF-8, cut at a character.
    mutating func append(name: String) {
        var utf8 = [UInt8](name.utf8)
        if utf8.count > WristcueProtocol.maxNameLength {
            var cut = WristcueProtocol.maxNameLength
            // Continuation bytes look like 10xxxxxx; don't end inside a character.
            while cut > 0, utf8[cut] & 0xC0 == 0x80 {
                cut -= 1
            }
            utf8 = Array(utf8[..<cut])
        }
        append(UInt8(utf8.count))
        append(contentsOf: utf8)
    }

    /// Hex string, for diagnostics and tests.
    public var hexString: String {
        map { String(format: "%02x", $0) }.joined()
    }

    public init?(hexString: String) {
        var data = Data()
        var chars = hexString.makeIterator()
        while let high = chars.next() {
            guard let low = chars.next(), let byte = UInt8(String([high, low]), radix: 16) else { return nil }
            data.append(byte)
        }
        self = data
    }
}

func readLE32(_ data: Data) -> UInt32 {
    let b = [UInt8](data)
    return UInt32(b[0]) | UInt32(b[1]) << 8 | UInt32(b[2]) << 16 | UInt32(b[3]) << 24
}

/// Random bytes from the system's secure generator (SecRandom on Apple, getrandom on Linux).
public func randomBytes(_ count: Int) -> Data {
    var generator = SystemRandomNumberGenerator()
    return Data((0..<count).map { _ in UInt8.random(in: .min ... .max, using: &generator) })
}
