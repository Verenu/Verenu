// Answers one line of JSON per question from platform.mjs.
import ApplicationServices
import Darwin
import Foundation

typealias Responsible = @convention(c) (pid_t) -> pid_t
let responsible: Responsible? = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "responsibility_get_pid_responsible_for_pid")
    .map { unsafeBitCast($0, to: Responsible.self) }

// Without it, the helpers of any other app would count as ours.
if responsible == nil {
    FileHandle.standardError.write(Data("This macOS does not say which app a WebKit helper belongs to\n".utf8))
    exit(1)
}

struct Process { let pid: pid_t, parent: pid_t, started: Double, name: String }

func everyProcess() -> [Process] {
    var pids = [pid_t](repeating: 0, count: 8192)
    let count = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
    return pids.prefix(Int(max(0, count))).compactMap { pid in
        var info = proc_bsdinfo()
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, Int32(MemoryLayout<proc_bsdinfo>.size)) > 0 else { return nil }
        var path = [CChar](repeating: 0, count: 4096)
        proc_pidpath(pid, &path, UInt32(path.count))
        let started = Double(info.pbi_start_tvsec) + Double(info.pbi_start_tvusec) / 1e6
        return Process(pid: pid, parent: pid_t(info.pbi_ppid), started: started, name: (String(cString: path) as NSString).lastPathComponent)
    }
}

/// The tree below `root`, and WebKit's helpers. launchd starts those, so only the
/// process the system holds responsible for them says whose they are.
func family(_ root: pid_t) -> [Process] {
    let all = everyProcess()
    guard let first = all.first(where: { $0.pid == root }) else { return [] }
    let owner = responsible?(root) ?? root
    var ids: Set<pid_t> = [root]
    var grown = true
    while grown {
        grown = false
        for one in all where !ids.contains(one.pid) && one.started >= first.started - 0.01 {
            let webkit = one.name.hasPrefix("com.apple.WebKit.")
            let ours = responsible.map { [root, owner].contains($0(one.pid)) } ?? false
            if ids.contains(one.parent) || (webkit && ours) { ids.insert(one.pid); grown = true }
        }
    }
    return all.filter { ids.contains($0.pid) }
}

func sizes(_ pid: pid_t) -> [String: UInt64]? {
    var usage = rusage_info_v4()
    let result = withUnsafeMutablePointer(to: &usage) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
    }
    return result == 0 ? ["footprint": usage.ri_phys_footprint, "resident": usage.ri_resident_size] : nil
}

func mainShown(_ root: pid_t) -> Bool {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.contains { one in
        guard one[kCGWindowOwnerPID as String] as? pid_t == root, one[kCGWindowLayer as String] as? Int == 0,
              let bounds = one[kCGWindowBounds as String] as? [String: Double] else { return false }
        return (bounds["Width"] ?? 0) > 600
    }
}

func closeMain(_ root: pid_t) throws {
    struct Refused: Error, CustomStringConvertible { let description: String }
    let app = AXUIElementCreateApplication(root)
    var value: CFTypeRef?
    let found = AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value)
    for window in value as? [AXUIElement] ?? [] {
        var button: CFTypeRef?
        guard AXUIElementCopyAttributeValue(window, kAXCloseButtonAttribute as CFString, &button) == .success, let button else { continue }
        if AXUIElementPerformAction(button as! AXUIElement, kAXPressAction as CFString) == .success { return }
    }
    throw Refused(description: "Could not press the close button (\(found.rawValue)). Give this terminal Accessibility access")
}

while let line = readLine() {
    let words = line.split(separator: " ")
    let pid = words.count > 1 ? pid_t(words[1]) ?? 0 : 0
    var answer: Any = true
    do {
        switch words.first {
        case "shown": answer = mainShown(pid)
        case "close": try closeMain(pid)
        case "processes":
            answer = family(pid).compactMap { one -> [String: Any]? in
                guard let memory = sizes(one.pid) else { return nil }
                return ["pid": Int(one.pid), "name": one.pid == pid ? "Verenu" : one.name, "bytes": memory["footprint"]!, "detail": memory]
            }
        default: break
        }
    } catch { answer = ["error": "\(error)"] }
    let data = try! JSONSerialization.data(withJSONObject: answer, options: [.fragmentsAllowed])
    print(String(decoding: data, as: UTF8.self))
    fflush(stdout)
}
