import AppKit
import Foundation

/// The running Rust core. One per app. Commands go in as JSON; events come back on the
/// core's threads and are handed to the main actor.
final class Engine: @unchecked Sendable {
    private var handle: OpaquePointer?
    private let onEvent: @Sendable ([String: Any]) -> Void

    /// Where this installation keeps its identity. A development build has its own folder.
    static var stateFolder: URL {
        #if DEBUG
        if let override = ProcessInfo.processInfo.environment["REMVANTA_STATE_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        #endif
        let name = (Bundle.main.object(forInfoDictionaryKey: "RemvantaStateFolder") as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "Remvanta"
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support")
        return base.appendingPathComponent(name, isDirectory: true)
    }

    /// Where files received in a session are saved: a folder of its own inside Downloads.
    static var receivedFilesFolder: URL {
        #if DEBUG
        // A test run keeps its files with its state, away from the real Downloads folder.
        if let override = ProcessInfo.processInfo.environment["REMVANTA_STATE_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true).appendingPathComponent("Received", isDirectory: true)
        }
        #endif
        let downloads = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Downloads")
        return downloads.appendingPathComponent(stateFolder.lastPathComponent, isDirectory: true)
    }

    static var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }

    init?(onEvent: @escaping @Sendable ([String: Any]) -> Void) {
        self.onEvent = onEvent
        guard remvanta_abi_version() == UInt32(REMVANTA_ABI_VERSION) else { return nil }
        HardwareKey.install()
        let version = ProcessInfo.processInfo.operatingSystemVersion
        let config: [String: Any] = [
            "state_dir": Self.stateFolder.path,
            "platform": "macos",
            "os_version": "macOS \(version.majorVersion).\(version.minorVersion).\(version.patchVersion)",
            "app_version": Self.appVersion,
            "computer_name": Host.current().localizedName ?? "Mac",
            "can_host": true,
            "system_input": true,
            "files_dir": Self.receivedFilesFolder.path,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: config), let json = String(data: data, encoding: .utf8) else { return nil }
        let context = Unmanaged.passUnretained(self).toOpaque()
        handle = json.withCString { text in
            remvanta_engine_start(text, context, { context, json in
                guard let context, let json else { return }
                let engine = Unmanaged<Engine>.fromOpaque(context).takeUnretainedValue()
                let data = Data(bytes: json, count: strlen(json))
                if let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    engine.onEvent(object)
                }
            }, { _, session, width, height, pixels, stride in
                guard let session, let pixels else { return }
                let id = UUID(uuid: UnsafeRawPointer(session).loadUnaligned(as: uuid_t.self))
                FrameRouter.shared.deliver(id, width: Int(width), height: Int(height), pixels: pixels, stride: Int(stride))
            })
        }
        if handle == nil { return nil }
    }

    func send(_ command: [String: Any]) {
        guard let handle, let data = try? JSONSerialization.data(withJSONObject: command), let json = String(data: data, encoding: .utf8) else { return }
        _ = json.withCString { remvanta_engine_send(handle, $0) }
    }

    /// Ends every session and waits for the core to stop. Called once, when the app quits.
    func stop() {
        guard let handle else { return }
        self.handle = nil
        remvanta_engine_stop(handle)
    }
}

/// Hands decoded pictures to the view that shows their session. Called on a core thread.
final class FrameRouter: @unchecked Sendable {
    static let shared = FrameRouter()
    private let lock = NSLock()
    private var surfaces: [UUID: VideoSurface] = [:]

    func attach(_ surface: VideoSurface, to session: UUID) {
        lock.withLock { surfaces[session] = surface }
    }

    func detach(_ session: UUID) {
        lock.withLock { _ = surfaces.removeValue(forKey: session) }
    }

    func deliver(_ session: UUID, width: Int, height: Int, pixels: UnsafePointer<UInt8>, stride: Int) {
        let surface = lock.withLock { surfaces[session] }
        surface?.show(width: width, height: height, pixels: pixels, stride: stride)
    }
}
