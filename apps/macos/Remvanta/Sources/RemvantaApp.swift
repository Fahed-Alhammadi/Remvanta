import AppKit
import SwiftUI

@main
struct RemvantaApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    private let model = AppModel.shared

    var body: some Scene {
        Window("Remvanta", id: "main") {
            MainWindow(model: model)
        }
        .defaultSize(width: 900, height: 600)
        .commands {
            CommandGroup(replacing: .newItem) {}
            CommandGroup(after: .appInfo) {
                if Updater.shared.isAvailable { Button("Check for Updates…") { Updater.shared.check() } }
            }
        }

        MenuBarExtra {
            StatusMenu(model: model)
        } label: {
            // Filled while someone is connected to this Mac.
            Image(systemName: model.hostSessions.isEmpty ? "rectangle.on.rectangle" : "rectangle.inset.filled.on.rectangle")
                .accessibilityLabel(model.hostSessions.isEmpty ? "Remvanta" : "Remvanta, this Mac is being shared")
        }
    }
}

private struct StatusMenu: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        if model.hostSessions.isEmpty {
            Text(model.state.enrolled ? (model.state.hosting ? "Nobody is connected to this Mac" : "Requests to this Mac are off") : "This Mac is not added to a server")
        } else {
            ForEach(model.hostSessions) { session in
                Text("\(session.peerName.isEmpty ? "Someone" : session.peerName): \(session.canControl ? "viewing and controlling" : "viewing")")
            }
            Button("Stop Sharing This Mac") { model.endAllHostSessions() }
        }
        Divider()
        Button("Open Remvanta") {
            openWindow(id: "main")
            NSApp.activate()
        }
        Divider()
        Button("Quit Remvanta") { NSApp.terminate(nil) }.keyboardShortcut("q")
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        let model = AppModel.shared
        model.onControllerSession = { SessionWindows.shared.open($0) }
        model.onRequestsChanged = { HostingPresenter.shared.requestsChanged() }
        model.onHostSessionsChanged = { HostingPresenter.shared.hostSessionsChanged() }
        model.start()
        Updater.shared.start()
        // Started by the system at sign-in: stay in the menu bar and open no window.
        if LoginItem.supported && LoginItem.startedAtLogin {
            DispatchQueue.main.async { NSApp.windows.filter(\.canBecomeMain).forEach { $0.close() } }
        }
        #if DEBUG
        DebugHooks.start()
        #endif
    }

    /// Closing the window does not stop a Mac from being reachable: the menu bar item stays.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let model = AppModel.shared
        guard !model.hostSessions.isEmpty || model.sessions.values.contains(where: { $0.state != "ended" }) else { return .terminateNow }
        let alert = NSAlert()
        alert.messageText = "Quit Remvanta and end the session?"
        alert.informativeText = "A session is in progress. Quitting ends it."
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Quit")
        return alert.runModal() == .alertSecondButtonReturn ? .terminateNow : .terminateCancel
    }

    func applicationWillTerminate(_ notification: Notification) {
        // Ends every session and lets go of any input held on the other side.
        AppModel.shared.stop()
    }
}
