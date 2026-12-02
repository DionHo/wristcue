import SwiftUI

/// Paired computers (switch, forget, pair another) and the settings.
struct ComputersView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @Binding var path: [Route]
    @AppStorage("crown.enabled") private var crownEnabled = true
    @AppStorage("runtime.enabled") private var keepAwake = true
    @AppStorage("keys.enabled") private var keysEnabled = false

    var body: some View {
        List {
            Section {
                ForEach(remote.computers) { computer in
                    Button {
                        remote.select(computer)
                        path.removeAll()
                    } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: computer.name)
                                    .font(.headline)
                                    .lineLimit(1)
                                status(for: computer)
                            }
                            Spacer(minLength: 0)
                            if computer.id == remote.current?.id {
                                Image(systemName: "checkmark")
                                    .foregroundStyle(.tint)
                            }
                        }
                    }
                    .swipeActions {
                        Button(role: .destructive) {
                            remote.forget(computer)
                        } label: {
                            Label("Forget", systemImage: "trash")
                        }
                    }
                }
                Button {
                    path.removeAll()
                    remote.startPairing()
                } label: {
                    Label("Pair computer", systemImage: "plus")
                        .foregroundStyle(.tint)
                }
            } footer: {
                Text("Swipe left to forget a computer.")
            }

            Section("Settings") {
                Toggle(isOn: $crownEnabled) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Crown: next/back")
                        Text("Up/down with the arrow keys")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                Toggle(isOn: $keysEnabled) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Arrow keys")
                        Text("Third screen of the mode switch")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                .onChange(of: keysEnabled) { _, enabled in
                    // Don't come back from the settings to a screen that was just switched off.
                    if !enabled, remote.mode == .keys {
                        remote.mode = .slides
                    }
                }
                Toggle(isOn: $keepAwake) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Keep awake")
                        Text("Session of up to one hour")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                NavigationLink(value: Route.tips) {
                    Text("Tips for talks")
                }
                NavigationLink(value: Route.diagnostics) {
                    Text("Diagnostics")
                }
            }
        }
        .navigationTitle("Computers")
    }

    @ViewBuilder
    private func status(for computer: PairedComputer) -> some View {
        if computer.id == remote.current?.id {
            switch remote.link {
            case .ready:
                Text("Connected").font(.footnote).foregroundStyle(.green)
            case .connecting, .authenticating:
                Text("Connecting …").font(.footnote).foregroundStyle(.secondary)
            case .searching, .idle:
                Text("Looking …").font(.footnote).foregroundStyle(.secondary)
            case .unknownToComputer:
                Text("Pair again").font(.footnote).foregroundStyle(.orange)
            }
        } else {
            Text("Last used \(computer.lastUsed.formatted(.relative(presentation: .named)))")
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
    }
}

struct TipsView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Text("Swipe left over the buttons to get here (on the mouse pad, over the buttons below it).")
                    .font(.footnote)
                Text("Before the talk")
                    .font(.headline)
                Text("Settings › General › Return to Clock › Slidecue › Custom › After 1 hour. Otherwise the watch goes back to the clock face after two minutes and the link ends.")
                    .font(.footnote)
                Text("During the talk")
                    .font(.headline)
                Text("Don't press the crown and don't cover the screen with your hand: both send the app away at once.")
                    .font(.footnote)
                Text("Double Tap only works with the wrist raised. Tapping the dimmed screen changes the slide too.")
                    .font(.footnote)
                Text("A short tap on your wrist confirms that the computer changed the slide. A longer buzz means it did not answer.")
                    .font(.footnote)
                Text("Mouse pad")
                    .font(.headline)
                Text("Quick swipes carry the pointer further than slow ones. Move your finger to the edge and hold it there: the pointer keeps going, faster the further out you hold it.")
                    .font(.footnote)
                Text("Arrow keys")
                    .font(.headline)
                Text("Switch them on in the settings: the button at the bottom right then steps through slides, mouse pad and arrow keys. With the arrow keys, Double Tap presses Enter and the crown sends up and down.")
                    .font(.footnote)
            }
            .padding(.horizontal, 4)
        }
        .navigationTitle("Tips")
    }
}

struct DiagnosticsView: View {
    @ObservedObject var log: DiagnosticsLog

    var body: some View {
        List {
            Section {
                ShareLink(item: log.text) {
                    Label("Share log", systemImage: "square.and.arrow.up")
                }
            } footer: {
                Text("While the debug log is on in Slidecue on the computer, these lines go there too.")
            }
            ForEach(log.entries.reversed()) { entry in
                VStack(alignment: .leading, spacing: 1) {
                    Text(entry.time, format: .dateTime.day().month().hour().minute().second())
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                    Text(verbatim: entry.text)
                        .font(.footnote)
                }
            }
        }
        .navigationTitle("Diagnostics")
    }
}
