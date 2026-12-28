// Only the disposable hosted macOS runner launches a normal, visible release window.
// No diagnostic mode, Accessibility permission, screen capture or UI scripting.
import AppKit
import CoreGraphics
import Foundation

enum Failure: Error {
    case hostedRunnerRequired, earlyExit(Int32), noApplicationWindow, missingMailbox, wrongInstance
}

func smokeTest() throws {
    let environment = ProcessInfo.processInfo.environment
    guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted" else {
        throw Failure.hostedRunnerRequired
    }
    let files = FileManager.default
    let root = URL(fileURLWithPath: files.currentDirectoryPath)
    let temp = files.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    let home = temp.appendingPathComponent("home", isDirectory: true)
    try files.createDirectory(at: home, withIntermediateDirectories: true)
    defer { try? files.removeItem(at: temp) }
    let unzip = Process()
    unzip.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
    unzip.arguments = ["-x", "-k", root.appendingPathComponent("dist/MailGull-arm64.zip").path, temp.path]
    try unzip.run()
    unzip.waitUntilExit()
    guard unzip.terminationStatus == 0 else { throw Failure.earlyExit(unzip.terminationStatus) }

    let process = Process()
    process.executableURL = temp.appendingPathComponent("MailGull.app/Contents/MacOS/MailGull")
    process.currentDirectoryURL = temp
    process.environment = ["HOME": home.path, "CFFIXED_USER_HOME": home.path, "TMPDIR": temp.path,
                           "PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "en_US.UTF-8"]
    try process.run()
    defer {
        if process.isRunning { process.terminate() }
        process.waitUntilExit()
    }
    let pid = process.processIdentifier
    let deadline = Date().addingTimeInterval(30)
    var frames = 0
    while Date() < deadline {
        guard process.isRunning else { throw Failure.earlyExit(process.terminationStatus) }
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] ?? []
        let found = windows.contains { item in
            guard (item[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
                  item[kCGWindowLayer as String] as? Int == 0,
                  let bounds = item[kCGWindowBounds as String] as? [String: Double] else { return false }
            return (bounds["Width"] ?? 0) >= 800 && (bounds["Height"] ?? 0) >= 500
        }
        frames = found ? frames + 1 : 0
        if frames >= 5 { break }
        Thread.sleep(forTimeInterval: 0.25)
    }
    guard frames >= 5 else { throw Failure.noApplicationWindow }
    let base = home.appendingPathComponent("Library/Application Support/MailGull")
    let owner = try String(contentsOf: base.appendingPathComponent("instance.lock"), encoding: .utf8)
    guard owner == String(pid) else { throw Failure.wrongInstance }
    let paths = try files.subpathsOfDirectory(atPath: base.path)
    guard paths.contains(where: { $0.hasSuffix("/mail.sqlite") }) else { throw Failure.missingMailbox }
    print("Release started from ZIP with its own visible window and isolated mailbox")
}

do {
    try smokeTest()
} catch {
    print("Release startup failed", error)
    exit(1)
}
