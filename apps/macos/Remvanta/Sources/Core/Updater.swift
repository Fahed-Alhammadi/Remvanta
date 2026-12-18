// App updates with Sparkle 2, the standard updater for a native Mac app.
//
// Sparkle reads SUFeedURL (appcast.xml of the newest GitHub release, never the GitHub API),
// checks once a day and downloads a new version in the background. It installs only an
// update whose EdDSA signature matches SUPublicEDKey, this project's own update key.
// Remvanta never restarts by itself: a downloaded update is installed when the app quits,
// or at once with "Restart to Update". The Settings switch turns the daily check off.
//
// A development build has no feed (empty keys in Info.plist) and so no updater at all.
import AppKit
import Sparkle

@MainActor
final class Updater: NSObject, ObservableObject {
    static let shared = Updater()

    private var controller: SPUStandardUpdaterController?
    private var installNow: (() -> Void)?
    private var started = false
    /// The version that is downloaded and waiting, if any.
    @Published private(set) var readyVersion: String?

    var isAvailable: Bool { controller != nil }

    override private init() {
        super.init()
        let info = Bundle.main.infoDictionary ?? [:]
        guard let feed = info["SUFeedURL"] as? String, !feed.isEmpty, let key = info["SUPublicEDKey"] as? String, !key.isEmpty else { return }
        controller = SPUStandardUpdaterController(startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil)
    }

    func start() {
        guard let controller, !started else { return }
        started = true
        setAutomatic(UserDefaults.standard.object(forKey: "automaticUpdates") as? Bool ?? true)
        try? controller.updater.start()
    }

    func setAutomatic(_ on: Bool) {
        guard let updater = controller?.updater else { return }
        if updater.automaticallyChecksForUpdates != on { updater.automaticallyChecksForUpdates = on }
        if updater.automaticallyDownloadsUpdates != on { updater.automaticallyDownloadsUpdates = on }
    }

    /// A check the person starts always runs. Sparkle's own window says what it found.
    func check() { controller?.checkForUpdates(nil) }

    func install() {
        guard let installNow else { return check() }
        self.installNow = nil
        installNow()
    }
}

extension Updater: SPUUpdaterDelegate {
    nonisolated func updater(_ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
                             immediateInstallationBlock immediateInstallHandler: @escaping () -> Void) -> Bool {
        let version = item.displayVersionString
        nonisolated(unsafe) let handler = immediateInstallHandler
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                self.installNow = handler
                self.readyVersion = version
            }
        }
        return true
    }
}
