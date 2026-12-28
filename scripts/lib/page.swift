// Reads and uses the page in the window of a Mac app as a screen reader does. For scripts/release-mac.sh: the app of a
// release has no test hooks.
//
//   page <pid> has <words>                     exit 0 when the page shows them
//   page <pid> send <words> <button>           puts the words into the page's text field and presses the button
//   page <pid> show                            prints what the page shows
//
// Needs the permission "Accessibility" for whoever starts it. GitHub's runners give it to what a job starts.
import ApplicationServices
import Foundation

func stop(_ why: String, _ code: Int32) -> Never {
    FileHandle.standardError.write(Data((why + "\n").utf8))
    exit(code)
}
func value(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var found: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &found) == .success ? found : nil
}
/// Every element under this one, the app's menus left out.
func all(_ element: AXUIElement, depth: Int = 0) -> [AXUIElement] {
    let inside = value(element, depth == 0 ? kAXWindowsAttribute : kAXChildrenAttribute) as? [AXUIElement] ?? []
    return [element] + (depth < 40 ? inside.flatMap { all($0, depth: depth + 1) } : [])
}
func role(_ element: AXUIElement) -> String { value(element, kAXRoleAttribute) as? String ?? "" }
func words(_ element: AXUIElement) -> [String] {
    [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute].compactMap { value(element, $0) as? String }.filter { !$0.isEmpty }
}

let given = Array(CommandLine.arguments.dropFirst())
guard given.count >= 2, let pid = pid_t(given[0]) else { stop("usage: page <pid> has <words> | send <words> <button> | show", 64) }
guard AXIsProcessTrusted() else { stop("this Mac does not let this program read what a window shows (Accessibility)", 3) }
let app = AXUIElementCreateApplication(pid)
// A web view offers its page only once somebody asks for it like this.
AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)

// Only what is inside the page: the title of the window is there without one.
func page() -> [AXUIElement] { all(app).filter { role($0) == "AXWebArea" }.flatMap { all($0, depth: 1) } }
switch (given[1], given.count) {
case ("show", 2):
    for element in page() { for text in words(element) { print(role(element), text) } }
case ("has", 3):
    exit(page().contains { words($0).contains { $0.contains(given[2]) } } ? 0 : 1)
case ("send", 4):
    guard let field = page().first(where: { role($0) == kAXTextFieldRole as String }) else { stop("the page has no text field", 1) }
    AXUIElementSetAttributeValue(field, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    guard AXUIElementSetAttributeValue(field, kAXValueAttribute as CFString, given[2] as CFString) == .success else { stop("the text field takes nothing", 1) }
    // The button can be pressed once the page has taken the words.
    for _ in 0..<20 {
        Thread.sleep(forTimeInterval: 0.25)
        if let button = page().first(where: { role($0) == kAXButtonRole as String && words($0).contains(given[3]) }),
           value(button, kAXEnabledAttribute) as? Bool == true, AXUIElementPerformAction(button, kAXPressAction as CFString) == .success { exit(0) }
    }
    stop("the button \(given[3]) cannot be pressed", 1)
default:
    stop("usage: page <pid> has <words> | send <words> <button> | show", 64)
}
