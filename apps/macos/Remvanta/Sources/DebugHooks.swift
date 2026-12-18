#if DEBUG
import AppKit

/// Lets a development build be driven without clicking, for tests and screenshots. None of
/// this exists in a release build.
///
///   REMVANTA_STATE_DIR      use this folder instead of Application Support (Engine.swift)
///   REMVANTA_OPEN_PANE      devices, thisMac or settings (MainWindow.swift)
///   REMVANTA_OPEN_PAGE      about (Settings.swift)
///   REMVANTA_AUTOCONNECT    a device id: connect to it as soon as the list has it
///   REMVANTA_AUTOCONTROL=1  ask for control too
///   REMVANTA_AUTOAPPROVE=1  allow every request, view only (the test's own controller)
///   REMVANTA_WINDOW_IDS     a file: the app writes "<title>\t<window number>" lines to it
@MainActor
enum DebugHooks {
    private static var connected = false

    static func start() {
        let environment = ProcessInfo.processInfo.environment
        NSApp.activate()
        Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            MainActor.assumeIsolated {
                let model = AppModel.shared
                if !connected, let wanted = environment["REMVANTA_AUTOCONNECT"].flatMap(UUID.init(uuidString:)),
                   let device = model.devices.first(where: { $0.id == wanted && $0.isOnline }) {
                    connected = true
                    model.connect(to: device, control: environment["REMVANTA_AUTOCONTROL"] == "1")
                }
                if environment["REMVANTA_AUTOAPPROVE"] == "1", let request = model.requests.first {
                    model.decide(request, approve: true, capabilities: ["view"])
                }
                if let path = environment["REMVANTA_WINDOW_IDS"] {
                    let lines = NSApp.windows.filter(\.isVisible).map { "\($0.title.isEmpty ? ($0.accessibilityLabel() ?? "untitled") : $0.title)\t\($0.windowNumber)" }
                    try? lines.joined(separator: "\n").write(toFile: path, atomically: true, encoding: .utf8)
                }
            }
        }
    }
}
#endif
