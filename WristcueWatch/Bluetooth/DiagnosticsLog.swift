import Foundation

/// A rolling record of what happened on the Bluetooth link, kept in a file so that it
/// survives the app being closed or suspended.
///
/// There is no way to read logs from the watch without Xcode. The list can be opened on
/// the watch (Computers › Diagnostics) and shared from there. While the PC's debug log is
/// on, `RemoteCentral` also sends the lines to the PC, so one file there shows both sides.
final class DiagnosticsLog: ObservableObject {
    struct Entry: Identifiable {
        let id: Int
        let time: Date
        let text: String

        /// Time of day with milliseconds and the text, as sent to the PC.
        var line: String {
            "\(DiagnosticsLog.timeFormat.string(from: time)) \(text)"
        }
    }

    private static let capacity = 400
    /// Rewritten from the entries in memory once it grows past this.
    private static let fileLimit = 200_000

    private static let timeFormat: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "HH:mm:ss.SSS"
        return format
    }()

    private static let fileFormat: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd HH:mm:ss.SSS"
        return format
    }()

    @Published private(set) var entries: [Entry] = []
    private var counter = 0
    private let file: URL?
    private var fileSize = 0

    /// `persistent: false` for the simulator's demo mode, which must not touch the file.
    init(persistent: Bool) {
        file = persistent
            ? FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first?.appendingPathComponent("diagnostics.log")
            : nil
        load()
    }

    func add(_ text: String) {
        counter += 1
        let entry = Entry(id: counter, time: Date(), text: text)
        entries.append(entry)
        if entries.count > DiagnosticsLog.capacity {
            entries.removeFirst(entries.count - DiagnosticsLog.capacity)
        }
        append(entry)
    }

    /// Entries newer than `id`, at most the last `limit` of them.
    func entries(after id: Int, limit: Int) -> [Entry] {
        Array(entries.filter { $0.id > id }.suffix(limit))
    }

    /// Everything, with dates, for sharing.
    var text: String {
        entries.map(Self.fileLine).joined()
    }

    // MARK: File

    private static func fileLine(_ entry: Entry) -> String {
        "\(fileFormat.string(from: entry.time)) \(entry.text)\n"
    }

    private func load() {
        guard let file, let data = try? Data(contentsOf: file) else { return }
        fileSize = data.count
        let lines = String(decoding: data, as: UTF8.self).split(separator: "\n").suffix(DiagnosticsLog.capacity)
        for line in lines {
            // "yyyy-MM-dd HH:mm:ss.SSS text": 23 characters of date, a space, the text.
            guard line.count > 24, let time = Self.fileFormat.date(from: String(line.prefix(23))) else { continue }
            counter += 1
            entries.append(Entry(id: counter, time: time, text: String(line.dropFirst(24))))
        }
    }

    private func append(_ entry: Entry) {
        guard let file else { return }
        if fileSize > DiagnosticsLog.fileLimit {
            let all = Data(text.utf8)
            try? all.write(to: file, options: .atomic)
            fileSize = all.count
            return
        }
        let data = Data(Self.fileLine(entry).utf8)
        if let handle = try? FileHandle(forWritingTo: file) {
            defer { try? handle.close() }
            _ = try? handle.seekToEnd()
            try? handle.write(contentsOf: data)
        } else {
            try? data.write(to: file, options: .atomic)
        }
        fileSize += data.count
    }
}
