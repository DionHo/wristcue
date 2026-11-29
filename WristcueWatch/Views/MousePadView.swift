import SwiftUI
import WristcueKit

/// A touchpad like a Windows precision touchpad: drag moves the pointer, a tap clicks,
/// tap-then-hold-and-move drags (left button held), two quick taps double-click. Right
/// click has its own button; the crown scrolls.
struct MousePadView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @FocusState private var crownFocused: Bool
    @State private var crown = 0.0
    @State private var crownStep = 0
    @State private var gesture = TouchpadGesture()

    var body: some View {
        VStack(spacing: 6) {
            pad
            HStack(spacing: 6) {
                Button {
                    remote.click(.right)
                } label: {
                    Text("Right click")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))

                Button {
                    remote.mode = .slides
                } label: {
                    Image(systemName: "rectangle.on.rectangle")
                        .font(.title3)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.accentColor.opacity(0.22), foreground: .accentColor))
                .frame(width: 52)
                .accessibilityLabel("Back to slides")
            }
            .frame(height: 48)
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 4)
        .ignoresSafeArea(.container, edges: .bottom)
        .overlay(alignment: .top) {
            WarningBanner()
        }
        .focusable()
        .focused($crownFocused)
        .digitalCrownRotation($crown, from: -100_000, through: 100_000, by: 1, sensitivity: .medium, isContinuous: true, isHapticFeedbackEnabled: true)
        .onChange(of: crown) { _, value in
            let step = Int(value.rounded())
            // Crown up (clockwise) scrolls up, like a wheel turned away from you.
            remote.scroll(step - crownStep)
            crownStep = step
        }
        .onAppear {
            crownFocused = true
            crownStep = Int(crown.rounded())
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                StatusLink()
            }
        }
    }

    private var pad: some View {
        RoundedRectangle(cornerRadius: 22, style: .continuous)
            .fill(Color.gray.opacity(0.18))
            .overlay {
                VStack(spacing: 2) {
                    Image(systemName: "hand.draw")
                        .font(.title3)
                    Text("Drag moves · tap clicks")
                        .font(.footnote)
                        .multilineTextAlignment(.center)
                    LinkStateLabel()
                }
                .foregroundStyle(.secondary)
                .allowsHitTesting(false)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .onChanged { value in
                        gesture.changed(value, remote: remote)
                    }
                    .onEnded { value in
                        gesture.ended(value, remote: remote)
                    }
            )
            .accessibilityLabel("Touchpad")
    }
}

/// Turns one finger on the pad into pointer movement, clicks and drags.
///
/// A tap's click is held back for a moment. If the finger comes down again within that
/// time, the second touch decides: moving makes it a drag with the left button held, a
/// second tap makes a double-click, holding still gives back the single click. Without the
/// delay, a drag would start as click + press, which programs read as a double-click drag.
struct TouchpadGesture {
    /// Movement below this (points) still counts as a tap.
    private static let tapSlop: Double = 6
    private static let tapDuration: TimeInterval = 0.3
    /// How long a tap waits for a second touch.
    private static let clickDelay: TimeInterval = 0.25
    /// Pointer speed: points on the watch to points sent to the PC (the PC scales further).
    private static let gain: Double = 2.5

    private var start: Date?
    private var last: CGPoint?
    private var travelled: Double = 0
    private var followsTap = false
    private var dragging = false
    private var lastTapEnd: Date?
    private var pendingClick: DispatchWorkItem?

    mutating func changed(_ value: DragGesture.Value, remote: RemoteCentral) {
        guard let previous = last, start != nil else {
            // Finger down.
            start = Date()
            last = value.location
            travelled = 0
            if let click = pendingClick, let tapEnd = lastTapEnd, Date().timeIntervalSince(tapEnd) < Self.clickDelay {
                click.cancel()
                followsTap = true
            } else {
                followsTap = false
            }
            pendingClick = nil
            return
        }
        let dx = value.location.x - previous.x
        let dy = value.location.y - previous.y
        travelled += abs(dx) + abs(dy)
        last = value.location
        guard travelled > Self.tapSlop else { return }
        if followsTap, !dragging {
            dragging = true
            remote.press(.down)
        }
        remote.move(dx: dx * Self.gain, dy: dy * Self.gain)
    }

    mutating func ended(_ value: DragGesture.Value, remote: RemoteCentral) {
        defer {
            start = nil
            last = nil
            travelled = 0
            followsTap = false
        }
        if dragging {
            dragging = false
            lastTapEnd = nil
            remote.press(.up)
            return
        }
        let duration = start.map { Date().timeIntervalSince($0) } ?? 0
        let isTap = travelled <= Self.tapSlop && duration < Self.tapDuration
        if followsTap {
            // The first tap's click was held back; send it now, and a second one for a
            // second tap (double-click).
            remote.click()
            if isTap {
                remote.click()
            }
            lastTapEnd = nil
            return
        }
        guard isTap else { return }
        lastTapEnd = Date()
        let click = DispatchWorkItem { [weak remote] in
            remote?.click()
        }
        pendingClick = click
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.clickDelay, execute: click)
    }
}
