import SwiftUI

/// The presentation remote: a big Next button (tap, Double Tap, or the crown forward), a
/// smaller Back button (or the crown backward) and the switch to the mouse pad.
struct RemoteView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @AppStorage("crown.enabled") private var crownEnabled = true
    @FocusState private var crownFocused: Bool
    @State private var crown = 0.0
    @State private var crownStep = 0

    var body: some View {
        RemoteScreen {
            VStack(spacing: 6) {
                nextButton
                HStack(spacing: 6) {
                    Button {
                        guard SwipeGuard.shared.allowsTap else { return }
                        remote.previous()
                    } label: {
                        Label("Back", systemImage: "chevron.left")
                            .font(.body.weight(.semibold))
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))
                    .accessibilityLabel("Previous slide")

                    ModeButton()
                        .frame(width: 52)
                }
                .frame(height: 48)
            }
            .contentShape(Rectangle())
            .swipeLeftOpensComputers()
        }
        .focusable(crownEnabled)
        .focused($crownFocused)
        .digitalCrownRotation($crown, from: -100_000, through: 100_000, by: 1, sensitivity: .low, isContinuous: true, isHapticFeedbackEnabled: true)
        .onChange(of: crown) { _, value in
            // One detent = one slide. The low sensitivity keeps a brushing sleeve from
            // skipping slides.
            let step = Int(value.rounded())
            guard crownEnabled, step != crownStep else { return }
            if step > crownStep {
                remote.next()
            } else {
                remote.previous()
            }
            crownStep = step
        }
        .onAppear {
            crownFocused = crownEnabled
            crownStep = Int(crown.rounded())
        }
    }

    private var nextButton: some View {
        Button {
            guard SwipeGuard.shared.allowsTap else { return }
            remote.next()
        } label: {
            VStack(spacing: 2) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 46, weight: .bold))
                Text("Next")
                    .font(.title3.weight(.bold))
                LinkStateLabel()
            }
            .padding(.top, RemoteLayout.labelRoom)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .buttonStyle(PadButtonStyle(fill: Color.accentColor.opacity(remote.link == .ready ? 0.22 : 0.1), foreground: .accentColor))
        // Double Tap (watchOS 11+, wrist raised) presses this button.
        .handGestureShortcut(.primaryAction)
        .accessibilityLabel("Next slide")
    }
}

/// A remote screen that uses the whole display: the navigation bar is hidden and the
/// content reaches the top edge, under the clock, so the top pad is as large as the watch
/// allows. The PC's name sits inside that pad as a label that lets touches through.
struct RemoteScreen<Content: View>: View {
    /// The arrow keys show the name in their empty top-left cell instead.
    var showsLabel = true
    @ViewBuilder var content: Content

    var body: some View {
        ZStack(alignment: .topLeading) {
            content
                .padding(.horizontal, 4)
                .padding(.bottom, 4)
                .ignoresSafeArea(.container, edges: [.top, .bottom])
            if showsLabel {
                StatusLabel()
                    .padding(.leading, 12)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .top) {
            WarningBanner()
        }
        .toolbar(.hidden, for: .navigationBar)
    }
}

enum RemoteLayout {
    /// Kept free above what is centred in the top pad, for the PC's name.
    static let labelRoom: CGFloat = 28
}

/// Remembers when a finger swiped left over the buttons, so that the button under it does
/// not also fire when the finger lifts.
final class SwipeGuard {
    static let shared = SwipeGuard()
    private var swipedAt = Date.distantPast

    func noteSwipe() {
        swipedAt = Date()
    }

    var allowsTap: Bool {
        Date().timeIntervalSince(swipedAt) > 0.5
    }
}

extension View {
    /// Swiping left over these buttons opens the computer list and the settings, the way a
    /// watch app's next page is reached. Not on the mouse pad itself, where a swipe moves
    /// the pointer.
    func swipeLeftOpensComputers() -> some View {
        modifier(SwipeLeftOpensComputers())
    }
}

private struct SwipeLeftOpensComputers: ViewModifier {
    @Environment(\.openComputers) private var openComputers

    func body(content: Content) -> some View {
        content.simultaneousGesture(
            DragGesture(minimumDistance: 20)
                .onChanged { value in
                    if Self.isSwipeLeft(value.translation) {
                        SwipeGuard.shared.noteSwipe()
                    }
                }
                .onEnded { value in
                    guard Self.isSwipeLeft(value.translation) else { return }
                    SwipeGuard.shared.noteSwipe()
                    openComputers()
                }
        )
    }

    /// Mostly sideways and far enough that it was no sloppy tap; a slightly slipping finger
    /// still presses the button.
    private static func isSwipeLeft(_ translation: CGSize) -> Bool {
        translation.width <= -30 && abs(translation.width) > 1.5 * abs(translation.height)
    }
}

/// The switch at the bottom right of every mode: slides → mouse pad → (arrow keys, if
/// switched on) → slides. It shows where it leads, in the same place on every screen, so
/// tapping the same spot steps through the modes. The computer list has no button on these
/// screens (one at the top was hit by accident, and the crown press always leaves the
/// app): a swipe left over the buttons opens it, and VoiceOver offers it here.
struct ModeButton: View {
    @EnvironmentObject private var remote: RemoteCentral
    @Environment(\.openComputers) private var openComputers
    @AppStorage("keys.enabled") private var keysEnabled = false

    private var destination: RemoteMode {
        remote.mode.next(keysEnabled: keysEnabled)
    }

    var body: some View {
        Button {
            guard SwipeGuard.shared.allowsTap else { return }
            remote.cycleMode()
        } label: {
            Image(systemName: symbol)
                .font(.title3)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .buttonStyle(PadButtonStyle(fill: fill, foreground: destination == .slides ? .accentColor : .primary))
        .accessibilityLabel(label)
        .accessibilityAction(named: Text("Computers and settings")) {
            openComputers()
        }
    }

    private var symbol: String {
        switch destination {
        case .slides: return "rectangle.on.rectangle"
        case .mouse: return "cursorarrow.rays"
        case .keys: return "dpad"
        }
    }

    private var fill: Color {
        destination == .slides ? Color.accentColor.opacity(0.22) : Color.gray.opacity(0.3)
    }

    private var label: LocalizedStringKey {
        switch destination {
        case .slides: return "Back to slides"
        case .mouse: return "Mouse pad"
        case .keys: return "Arrow keys"
        }
    }
}

/// Large rounded pads that darken while pressed.
struct PadButtonStyle: ButtonStyle {
    var fill: Color
    var foreground: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(foreground)
            .background(fill.opacity(configuration.isPressed ? 0.6 : 1), in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}
