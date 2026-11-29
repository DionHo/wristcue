import SwiftUI
import WidgetKit

/// Complications for the watch face and the Smart Stack.
///
/// They are launchers: the remote only talks to the computer while the app is on screen,
/// so there is nothing live to show. Their job is to put the app one tap away before a talk.
@main
struct SlidecueWidgets: WidgetBundle {
    var body: some Widget {
        LauncherWidget()
    }
}

struct LauncherWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "SlidecueLauncher", provider: LauncherProvider()) { _ in
            LauncherView()
        }
        .configurationDisplayName("Slidecue")
        .description("Opens the presentation remote.")
        .supportedFamilies(LauncherView.families)
    }
}

struct LauncherEntry: TimelineEntry {
    let date: Date
}

/// The content never changes, so one entry is enough.
struct LauncherProvider: TimelineProvider {
    func placeholder(in context: Context) -> LauncherEntry {
        LauncherEntry(date: Date())
    }

    func getSnapshot(in context: Context, completion: @escaping (LauncherEntry) -> Void) {
        completion(LauncherEntry(date: Date()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<LauncherEntry>) -> Void) {
        completion(Timeline(entries: [LauncherEntry(date: Date())], policy: .never))
    }
}

struct LauncherView: View {
    static let families: [WidgetFamily] = [
        .accessoryCircular, .accessoryCorner, .accessoryInline, .accessoryRectangular,
    ]

    @Environment(\.widgetFamily) private var family

    private let symbol = "chevron.right.2"

    var body: some View {
        content
            .containerBackground(.fill.tertiary, for: .widget)
    }

    @ViewBuilder
    private var content: some View {
        switch family {
        case .accessoryInline:
            Label("Slidecue", systemImage: symbol)
        case .accessoryCorner:
            Image(systemName: symbol)
                .font(.title2.weight(.semibold))
                .widgetAccentable()
                .widgetLabel {
                    Text("Slidecue")
                }
        case .accessoryRectangular:
            HStack(spacing: 8) {
                Image(systemName: symbol)
                    .font(.title2.weight(.semibold))
                    .widgetAccentable()
                VStack(alignment: .leading, spacing: 1) {
                    Text("Slidecue")
                        .font(.headline)
                        .widgetAccentable()
                    Text("Tap to present")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
        default:
            ZStack {
                AccessoryWidgetBackground()
                Image(systemName: symbol)
                    .font(.title3.weight(.semibold))
                    .widgetAccentable()
            }
        }
    }
}
