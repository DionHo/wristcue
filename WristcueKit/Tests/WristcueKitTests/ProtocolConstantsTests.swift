import XCTest
@testable import WristcueKit

final class ProtocolConstantsTests: XCTestCase {
    /// The characteristics share the service's base so they are easy to recognise in a
    /// Bluetooth scanner; a typo in one of them would silently break discovery.
    func testUUIDsShareTheServiceBase() {
        let base = WristcueProtocol.serviceUUID.dropFirst(8)
        for uuid in [WristcueProtocol.infoUUID, WristcueProtocol.rxUUID, WristcueProtocol.txUUID] {
            XCTAssertEqual(uuid.dropFirst(8), base)
            XCTAssertNotNil(UUID(uuidString: uuid))
        }
        XCTAssertNotNil(UUID(uuidString: WristcueProtocol.serviceUUID))
    }

    /// The fallback is the 16-bit form CoreBluetooth and Windows both accept.
    func testShortServiceUUIDIsSixteenBits() {
        XCTAssertEqual(WristcueProtocol.shortServiceUUID.count, 4)
        XCTAssertNotNil(UInt16(WristcueProtocol.shortServiceUUID, radix: 16))
    }
}
