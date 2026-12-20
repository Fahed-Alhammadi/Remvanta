import AppKit
import ServiceManagement

/// Starts Remvanta when this user signs in to the Mac, so that the Mac can be reached again
/// after a restart without anyone opening the app. The system lists it under Login Items,
/// where the person can also turn it off.
///
/// A development build never registers and never removes anything: the entry belongs to the
/// installed app.
@MainActor
enum LoginItem {
    private static let key = "startAtLogin"

    static var supported: Bool {
        #if DEBUG
        false
        #else
        true
        #endif
    }

    /// The switch in Settings. On until the person turns it off.
    static var wanted: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? true }

    static func set(_ on: Bool, enrolled: Bool) {
        UserDefaults.standard.set(on, forKey: key)
        apply(enrolled: enrolled)
    }

    /// Registers once this Mac is added to a server, and takes the entry away when it is not, or the switch is off.
    static func apply(enrolled: Bool) {
        guard supported else { return }
        let service = SMAppService.mainApp
        do {
            if wanted && enrolled {
                if service.status != .enabled { try service.register() }
            } else if service.status == .enabled {
                try service.unregister()
            }
        } catch {
            NSLog("Remvanta could not change its login item: \(error.localizedDescription)")
        }
    }

    /// True when the system started the app at sign-in, not the person.
    static var startedAtLogin: Bool {
        guard let event = NSAppleEventManager.shared().currentAppleEvent, event.eventID == kAEOpenApplication else { return false }
        return event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }
}
