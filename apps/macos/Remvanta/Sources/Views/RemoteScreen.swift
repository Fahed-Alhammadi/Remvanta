import AppKit
import CoreVideo
import SwiftUI

/// Puts decoded pictures on a layer. `show` is called on a core thread.
final class VideoSurface: @unchecked Sendable {
    private let lock = NSLock()
    private var pool: CVPixelBufferPool?
    private var size = (width: 0, height: 0)
    private nonisolated(unsafe) weak var layer: CALayer?
    private let onSize: @Sendable (CGSize) -> Void

    init(layer: CALayer, onSize: @escaping @Sendable (CGSize) -> Void) {
        self.layer = layer
        self.onSize = onSize
    }

    func show(width: Int, height: Int, pixels: UnsafePointer<UInt8>, stride: Int) {
        guard width > 0, height > 0 else { return }
        var resized = false
        let pool: CVPixelBufferPool? = lock.withLock {
            if size.width != width || size.height != height || self.pool == nil {
                let attributes: [CFString: Any] = [
                    kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA,
                    kCVPixelBufferWidthKey: width,
                    kCVPixelBufferHeightKey: height,
                    kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
                ]
                var made: CVPixelBufferPool?
                CVPixelBufferPoolCreate(nil, nil, attributes as CFDictionary, &made)
                self.pool = made
                size = (width, height)
                resized = true
            }
            return self.pool
        }
        guard let pool else { return }
        var made: CVPixelBuffer?
        CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made)
        guard let buffer = made else { return }
        CVPixelBufferLockBaseAddress(buffer, [])
        if let base = CVPixelBufferGetBaseAddress(buffer) {
            let rowBytes = CVPixelBufferGetBytesPerRow(buffer)
            let copy = min(rowBytes, stride)
            for row in 0..<height {
                memcpy(base + row * rowBytes, pixels + row * stride, copy)
            }
        }
        CVPixelBufferUnlockBaseAddress(buffer, [])
        guard let surface = CVPixelBufferGetIOSurface(buffer)?.takeUnretainedValue() else { return }
        nonisolated(unsafe) let contents = surface
        let onSize = resized ? self.onSize : nil
        DispatchQueue.main.async { [weak self] in
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            self?.layer?.contents = contents
            CATransaction.commit()
            onSize?(CGSize(width: width, height: height))
        }
    }
}

/// Shows a remote screen and, when control was approved, sends the mouse and keyboard to it.
final class RemoteScreenNSView: NSView {
    let session: UUID
    var controls = false { didSet { if !controls { release() } } }
    private let videoLayer = CALayer()
    private var videoSize = CGSize.zero
    private var tracking: NSTrackingArea?
    private var lastMove = Date.distantPast
    private var scrollRest = CGPoint.zero
    private var modifiersDown: Set<UInt16> = []
    private var surface: VideoSurface?

    init(session: UUID) {
        self.session = session
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        videoLayer.contentsGravity = .resizeAspect
        videoLayer.magnificationFilter = .linear
        videoLayer.minificationFilter = .trilinear
        layer?.addSublayer(videoLayer)
        let surface = VideoSurface(layer: videoLayer) { [weak self] size in
            MainActor.assumeIsolated { self?.videoSize = size }
        }
        self.surface = surface
        FrameRouter.shared.attach(surface, to: session)
        setAccessibilityRole(.image)
        setAccessibilityLabel("Remote screen")
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    func detach() {
        release()
        FrameRouter.shared.detach(session)
    }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        videoLayer.frame = bounds
        CATransaction.commit()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    /// Where the picture is inside the view, keeping its shape.
    private var pictureRect: CGRect {
        guard videoSize.width > 0, videoSize.height > 0, bounds.width > 0, bounds.height > 0 else { return bounds }
        let scale = min(bounds.width / videoSize.width, bounds.height / videoSize.height)
        let size = CGSize(width: videoSize.width * scale, height: videoSize.height * scale)
        return CGRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2, width: size.width, height: size.height)
    }

    private func position(_ event: NSEvent) -> (x: Double, y: Double) {
        let point = convert(event.locationInWindow, from: nil)
        let rect = pictureRect
        guard rect.width > 1, rect.height > 1 else { return (0, 0) }
        return (min(max((point.x - rect.minX) / rect.width, 0), 1), min(max((point.y - rect.minY) / rect.height, 0), 1))
    }

    private func send(_ event: [String: Any]) {
        guard controls else { return }
        AppModel.shared.input(session, event)
    }

    /// Lets go of everything on the remote side. Sent when this view stops being in front.
    private func release() {
        modifiersDown.removeAll()
        AppModel.shared.input(session, ["t": "release"])
    }

    override func resignFirstResponder() -> Bool {
        if controls { release() }
        return super.resignFirstResponder()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
        if let window {
            NotificationCenter.default.addObserver(self, selector: #selector(windowLostFocus), name: NSWindow.didResignKeyNotification, object: window)
        }
    }

    @objc private func windowLostFocus() {
        if controls { release() }
    }

    // ---- mouse

    private func move(_ event: NSEvent) {
        // The pointer moves far more often than it is useful to send.
        let now = Date()
        guard now.timeIntervalSince(lastMove) >= 1.0 / 60 else { return }
        lastMove = now
        let p = position(event)
        send(["t": "move", "x": p.x, "y": p.y])
    }

    private func button(_ name: String, _ down: Bool, _ event: NSEvent) {
        if down { window?.makeFirstResponder(self) }
        let p = position(event)
        send(["t": "button", "button": name, "down": down, "x": p.x, "y": p.y])
    }

    override func mouseMoved(with event: NSEvent) { move(event) }
    override func mouseDragged(with event: NSEvent) { move(event) }
    override func rightMouseDragged(with event: NSEvent) { move(event) }
    override func otherMouseDragged(with event: NSEvent) { move(event) }
    override func mouseDown(with event: NSEvent) { button("left", true, event) }
    override func mouseUp(with event: NSEvent) { button("left", false, event) }
    override func rightMouseDown(with event: NSEvent) { button("right", true, event) }
    override func rightMouseUp(with event: NSEvent) { button("right", false, event) }
    override func otherMouseDown(with event: NSEvent) { button("middle", true, event) }
    override func otherMouseUp(with event: NSEvent) { button("middle", false, event) }

    override func scrollWheel(with event: NSEvent) {
        guard controls else { return }
        // A trackpad reports points; the contract carries lines.
        let unit: CGFloat = event.hasPreciseScrollingDeltas ? 10 : 1
        scrollRest.x += event.scrollingDeltaX / unit
        scrollRest.y += event.scrollingDeltaY / unit
        let dx = scrollRest.x.rounded(.towardZero), dy = scrollRest.y.rounded(.towardZero)
        guard dx != 0 || dy != 0 else { return }
        scrollRest.x -= dx
        scrollRest.y -= dy
        send(["t": "scroll", "dx": Double(max(min(dx, 100), -100)), "dy": Double(max(min(dy, 100), -100))])
    }

    // ---- keyboard

    override func keyDown(with event: NSEvent) { key(event.keyCode, true) }
    override func keyUp(with event: NSEvent) { key(event.keyCode, false) }

    /// With control on, shortcuts such as Command-C belong to the remote computer.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard controls, window?.firstResponder === self, event.type == .keyDown else { return super.performKeyEquivalent(with: event) }
        key(event.keyCode, true)
        return true
    }

    override func flagsChanged(with event: NSEvent) {
        guard let flag = Keys.modifierFlag(event.keyCode) else { return }
        let down = event.modifierFlags.contains(flag) && !modifiersDown.contains(event.keyCode)
        if down { modifiersDown.insert(event.keyCode) } else { modifiersDown.remove(event.keyCode) }
        key(event.keyCode, down)
    }

    private func key(_ keyCode: UInt16, _ down: Bool) {
        guard let code = Keys.code(keyCode) else { return }
        send(["t": "key", "code": code, "down": down])
    }
}

/// Mac key positions as the names the control channel uses.
enum Keys {
    private static let codes: [UInt16: String] = [
        0: "KeyA", 1: "KeyS", 2: "KeyD", 3: "KeyF", 4: "KeyH", 5: "KeyG", 6: "KeyZ", 7: "KeyX", 8: "KeyC", 9: "KeyV",
        10: "IntlBackslash", 11: "KeyB", 12: "KeyQ", 13: "KeyW", 14: "KeyE", 15: "KeyR", 16: "KeyY", 17: "KeyT",
        18: "Digit1", 19: "Digit2", 20: "Digit3", 21: "Digit4", 22: "Digit6", 23: "Digit5", 24: "Equal", 25: "Digit9",
        26: "Digit7", 27: "Minus", 28: "Digit8", 29: "Digit0", 30: "BracketRight", 31: "KeyO", 32: "KeyU",
        33: "BracketLeft", 34: "KeyI", 35: "KeyP", 36: "Enter", 37: "KeyL", 38: "KeyJ", 39: "Quote", 40: "KeyK",
        41: "Semicolon", 42: "Backslash", 43: "Comma", 44: "Slash", 45: "KeyN", 46: "KeyM", 47: "Period", 48: "Tab",
        49: "Space", 50: "Backquote", 51: "Backspace", 53: "Escape", 54: "MetaRight", 55: "MetaLeft", 56: "ShiftLeft",
        57: "CapsLock", 58: "AltLeft", 59: "ControlLeft", 60: "ShiftRight", 61: "AltRight", 62: "ControlRight",
        64: "F17", 65: "NumpadDecimal", 67: "NumpadMultiply", 69: "NumpadAdd", 71: "NumLock", 75: "NumpadDivide",
        76: "NumpadEnter", 78: "NumpadSubtract", 79: "F18", 80: "F19", 81: "NumpadEqual", 82: "Numpad0", 83: "Numpad1",
        84: "Numpad2", 85: "Numpad3", 86: "Numpad4", 87: "Numpad5", 88: "Numpad6", 89: "Numpad7", 90: "F20",
        91: "Numpad8", 92: "Numpad9", 96: "F5", 97: "F6", 98: "F7", 99: "F3", 100: "F8", 101: "F9", 103: "F11",
        105: "F13", 106: "F16", 107: "F14", 109: "F10", 111: "F12", 113: "F15", 114: "Insert", 115: "Home",
        116: "PageUp", 117: "Delete", 118: "F4", 119: "End", 120: "F2", 121: "PageDown", 122: "F1", 123: "ArrowLeft",
        124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp",
    ]

    static func code(_ keyCode: UInt16) -> String? { codes[keyCode] }

    static func modifierFlag(_ keyCode: UInt16) -> NSEvent.ModifierFlags? {
        switch keyCode {
        case 56, 60: .shift
        case 59, 62: .control
        case 58, 61: .option
        case 54, 55: .command
        case 57: .capsLock
        default: nil
        }
    }
}

struct RemoteScreen: NSViewRepresentable {
    let session: UUID
    let controls: Bool

    func makeNSView(context: Context) -> RemoteScreenNSView { RemoteScreenNSView(session: session) }

    func updateNSView(_ view: RemoteScreenNSView, context: Context) { view.controls = controls }

    static func dismantleNSView(_ view: RemoteScreenNSView, coordinator: ()) { view.detach() }
}
