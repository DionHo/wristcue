import Foundation

/// The info characteristic, read right after connecting: recognises a paired PC by its id
/// (Windows changes its Bluetooth address every time it starts advertising) and tells
/// whether the PC currently accepts a pairing.
public struct PCInfo: Equatable {
    public var pairingOpen: Bool
    /// The PC writes a debug log and wants the watch's diagnostics lines (`Command.log`).
    public var diagnostics: Bool
    public var pcID: Data
    public var name: String

    public init(pairingOpen: Bool, diagnostics: Bool = false, pcID: Data, name: String) {
        self.pairingOpen = pairingOpen
        self.diagnostics = diagnostics
        self.pcID = pcID
        self.name = name
    }

    public static func decode(_ data: Data) throws -> PCInfo {
        var reader = ByteReader(data)
        guard !data.isEmpty else { throw ProtocolError.empty }
        let version = try reader.u8()
        guard version == WristcueProtocol.version else { throw ProtocolError.version(version) }
        let flags = try reader.u8()
        let pcID = try reader.take(8)
        let name = try reader.name()
        return PCInfo(pairingOpen: flags & 0x01 != 0, diagnostics: flags & 0x02 != 0, pcID: pcID, name: name)
    }

    public var encoded: Data {
        let flags: UInt8 = (pairingOpen ? 0x01 : 0) | (diagnostics ? 0x02 : 0)
        var data = Data([WristcueProtocol.version, flags]) + pcID
        data.append(name: name)
        return data
    }
}
