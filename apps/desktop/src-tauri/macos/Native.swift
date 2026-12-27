// The small part of Remvanta for Mac that has to be Swift: the Secure Enclave holds this
// Mac's device key (CryptoKit), and the system starts the app at sign-in (ServiceManagement).
// build.rs makes a static library of this file; src/mac.rs calls the functions below.
// Nothing here decides anything: the rules live in the Rust code.
import AppKit
import CryptoKit
import Foundation
import Security
import ServiceManagement

/// Whether this Mac has a Secure Enclave. Without one the core keeps the key in a file
/// that only this user account can read, and the app says which of the two it is.
@_cdecl("remvanta_mac_key_available")
public func remvantaMacKeyAvailable() -> Bool {
    SecureEnclave.isAvailable
}

/// The four key operations of the core (1 create, 2 public key, 3 sign, 4 delete). Returns
/// the number of bytes written to `out`, or -1.
///
/// The key is made inside the Secure Enclave and cannot be read out. What the core keeps
/// (the "handle") is a sealed copy that only this Mac's Secure Enclave can use; nothing is
/// put in a keychain. It is the same handle the app before 0.4.0 wrote, so a Mac that was
/// added stays the same computer. The key may be used without asking the person, once the
/// Mac has been unlocked after it started: sessions also start while nobody is here.
@_cdecl("remvanta_mac_key")
public func remvantaMacKey(
    _ operation: Int32, _ handle: UnsafePointer<UInt8>?, _ handleLength: Int, _ message: UnsafePointer<UInt8>?, _ messageLength: Int,
    _ out: UnsafeMutablePointer<UInt8>?, _ capacity: Int
) -> Int32 {
    let handle = handle.map { Data(bytes: $0, count: handleLength) } ?? Data()
    let message = message.map { Data(bytes: $0, count: messageLength) } ?? Data()
    guard let result = keyOperation(operation, handle: handle, message: message), result.count <= capacity, let out else { return -1 }
    result.copyBytes(to: out, count: result.count)
    return Int32(result.count)
}

private func keyOperation(_ operation: Int32, handle: Data, message: Data) -> Data? {
    do {
        switch operation {
        case 1:
            guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, .privateKeyUsage, nil)
            else { return nil }
            return try SecureEnclave.P256.Signing.PrivateKey(accessControl: access).dataRepresentation
        case 2:
            return try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: handle).publicKey.x963Representation
        case 3:
            // CryptoKit hashes the message with SHA-256; the raw form is r then s, 64 bytes.
            return try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: handle).signature(for: message).rawRepresentation
        case 4:
            // The sealed copy is the only thing there is: the core removes its file.
            return Data()
        default:
            return nil
        }
    } catch {
        return nil
    }
}

/// Registers the app to start when this user signs in to the Mac, or takes that back. The
/// system lists it under Login Items, where the person can also turn it off. Returns 0
/// when the entry is as wanted afterwards.
@_cdecl("remvanta_mac_login_item")
public func remvantaMacLoginItem(_ wanted: Bool) -> Int32 {
    let service = SMAppService.mainApp
    do {
        if wanted {
            if service.status != .enabled { try service.register() }
        } else if service.status == .enabled {
            try service.unregister()
        }
        return 0
    } catch {
        NSLog("Remvanta could not change its login item: \(error.localizedDescription)")
        return 1
    }
}

/// True when the system started the app at sign-in, not the person. Only right while the
/// app is starting.
@_cdecl("remvanta_mac_started_at_login")
public func remvantaMacStartedAtLogin() -> Bool {
    guard let event = NSAppleEventManager.shared().currentAppleEvent, event.eventID == kAEOpenApplication else { return false }
    return event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
}

/// What the app before 0.4.0 remembered of its switch "Start Remvanta when I sign in":
/// 1 on, 0 off, -1 never touched. It kept it in the app's defaults, not in a file.
@_cdecl("remvanta_mac_old_start_choice")
public func remvantaMacOldStartChoice() -> Int32 {
    guard let chosen = UserDefaults.standard.object(forKey: "startAtLogin") as? Bool else { return -1 }
    return chosen ? 1 : 0
}

/// Whether the person this app runs for has the screen, unlocked. Not known means no.
@_cdecl("remvanta_mac_unlocked")
public func remvantaMacUnlocked() -> Bool {
    guard let session = CGSessionCopyCurrentDictionary() as? [String: Any],
          session[kCGSessionOnConsoleKey as String] as? Bool == true,
          session[kCGSessionLoginDoneKey as String] as? Bool == true
    else { return false }
    // The key is there only while the screen is locked.
    return session["CGSSessionScreenIsLocked"] as? Bool != true
}

@_cdecl("remvanta_mac_double_click_time")
public func remvantaMacDoubleClickTime() -> Double {
    NSEvent.doubleClickInterval
}

/// The panel beside the menu bar icon: round corners with nothing behind them, and on whichever desktop somebody is,
/// also beside an app in full screen. Called on the main thread.
@_cdecl("remvanta_mac_round_panel")
public func remvantaMacRoundPanel(_ pointer: UnsafeMutableRawPointer) {
    let window = Unmanaged<NSWindow>.fromOpaque(pointer).takeUnretainedValue()
    MainActor.assumeIsolated {
        window.isOpaque = false
        window.backgroundColor = .clear
        window.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        window.contentView?.wantsLayer = true
        window.contentView?.layer?.cornerRadius = 14
        window.contentView?.layer?.masksToBounds = true
        window.invalidateShadow()
    }
}

private let front = FrontApp()

/// Which app was in front when the panel came.
private final class FrontApp: @unchecked Sendable {
    private let lock = NSLock()
    private var app: NSRunningApplication?

    func swap(_ new: NSRunningApplication?) -> NSRunningApplication? {
        lock.lock()
        defer { lock.unlock() }
        let old = app
        app = new
        return old
    }
}

@_cdecl("remvanta_mac_remember_front")
public func remvantaMacRememberFront() {
    let now = NSWorkspace.shared.frontmostApplication
    _ = front.swap(now == NSRunningApplication.current ? nil : now)
}

@_cdecl("remvanta_mac_front_again")
public func remvantaMacFrontAgain() {
    front.swap(nil)?.activate()
}
