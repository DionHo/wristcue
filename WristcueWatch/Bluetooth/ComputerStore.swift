import Foundation
import Security
import WristcueKit

/// A PC this watch is paired with. The pairing key itself lives in the keychain.
struct PairedComputer: Identifiable, Codable, Equatable {
    /// The PC id from its info characteristic, as hex.
    let id: String
    var name: String
    var lastUsed: Date

    var pcID: Data { Data(hexString: id) ?? Data() }
}

/// The paired PCs (UserDefaults) and their keys (keychain), plus this watch's own id.
///
/// The keychain works without an entitlement: every app may store items under its own
/// default access group. Items are bound to this device and readable after the first
/// unlock, which covers a watch that restarted in a pocket.
final class ComputerStore {
    private let defaults = UserDefaults.standard
    private let service = "io.github.dionho.wristcue.pairing"

    private enum Keys {
        static let computers = "computers"
        static let watchID = "watch.id"
        static let selected = "computers.selected"
    }

    /// The PC the watch connects to, as chosen in the list; kept across launches.
    var selectedID: String? {
        get { defaults.string(forKey: Keys.selected) }
        set { defaults.set(newValue, forKey: Keys.selected) }
    }

    /// Random, made once; tells the PC which key to use. Not secret.
    var watchID: Data {
        if let hex = defaults.string(forKey: Keys.watchID), let id = Data(hexString: hex), id.count == 8 {
            return id
        }
        let id = randomBytes(8)
        defaults.set(id.hexString, forKey: Keys.watchID)
        return id
    }

    func load() -> [PairedComputer] {
        guard let data = defaults.data(forKey: Keys.computers),
              let list = try? JSONDecoder().decode([PairedComputer].self, from: data) else { return [] }
        // A computer whose key went missing (keychain reset) can't connect; drop it.
        return list.filter { key(for: $0.id) != nil }.sorted { $0.lastUsed > $1.lastUsed }
    }

    func save(_ computers: [PairedComputer]) {
        if let data = try? JSONEncoder().encode(computers) {
            defaults.set(data, forKey: Keys.computers)
        }
    }

    func key(for id: String) -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess else { return nil }
        return result as? Data
    }

    @discardableResult
    func storeKey(_ key: Data, for id: String) -> Bool {
        deleteKey(for: id)
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecValueData as String: key,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }

    func deleteKey(for id: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
        ]
        SecItemDelete(query as CFDictionary)
    }
}
