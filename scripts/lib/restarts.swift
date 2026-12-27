// When an app that starts itself again is there, against when macOS says that the old one has ended: scripts/e2e-mac-update.sh.
//   restarts <path of the .app> <file>
// The Dock goes by that report. A copy that starts before it gets an icon of its own. Counting processes does not
// show it reliably: the overlap is a few milliseconds. Writes one line for each restart, in milliseconds: how long
// after the report the new copy started. A negative number is a second icon. Runs until the file is gone.
import AppKit

let bundle = CommandLine.arguments[1]
let file = CommandLine.arguments[2]
var ended: [pid_t: Double] = [:]
var started: [pid_t: Double] = [:]
var order: [pid_t] = []
var told = Set<pid_t>()

func begin(_ id: pid_t) -> Double? {
    var about = proc_bsdinfo()
    let size = Int32(MemoryLayout<proc_bsdinfo>.size)
    // What the app starts itself is not another copy: the system opened those.
    guard proc_pidinfo(id, PROC_PIDTBSDINFO, 0, &about, size) == size, about.pbi_ppid == 1 else { return nil }
    return Double(about.pbi_start_tvsec) + Double(about.pbi_start_tvusec) / 1e6
}

func look() {
    var all = [pid_t](repeating: 0, count: 8192)
    let count = Int(proc_listallpids(&all, Int32(all.count * MemoryLayout<pid_t>.size)))
    var path = [CChar](repeating: 0, count: 4096)
    for id in all.prefix(max(0, count)) where started[id] == nil {
        guard proc_pidpath(id, &path, UInt32(path.count)) > 0, String(cString: path).hasPrefix(bundle + "/"), let at = begin(id) else { continue }
        started[id] = at
        order.append(id)
    }
    for (old, new) in zip(order, order.dropFirst()) where !told.contains(new) {
        guard let end = ended[old], let start = started[new], let out = FileHandle(forWritingAtPath: file) else { continue }
        told.insert(new)
        out.seekToEndOfFile()
        out.write("\(Int(((start - end) * 1000).rounded()))\n".data(using: .utf8)!)
    }
}

let center = NSWorkspace.shared.notificationCenter
_ = center.addObserver(forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main) { note in
    let now = Date().timeIntervalSince1970
    guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
    ended[app.processIdentifier] = now
}
_ = Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { _ in
    look()
    if access(file, F_OK) != 0 { exit(0) }
}
RunLoop.main.run()
