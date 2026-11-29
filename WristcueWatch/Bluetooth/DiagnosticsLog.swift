import Foundation

/// A short rolling record of what happened on the Bluetooth link.
///
/// There is no way to read logs from the watch without Xcode. This list can be opened on
/// the watch itself (Computers › Diagnostics), so that a screenshot shows what happened
/// when something does not work.
final class DiagnosticsLog: ObservableObject {
    struct Entry: Identifiable {
        let id: Int
        let time: Date
        let text: String
    }

    private static let capacity = 100

    @Published private(set) var entries: [Entry] = []
    private var counter = 0

    func add(_ text: String) {
        counter += 1
        entries.append(Entry(id: counter, time: Date(), text: text))
        if entries.count > DiagnosticsLog.capacity {
            entries.removeFirst(entries.count - DiagnosticsLog.capacity)
        }
    }
}
