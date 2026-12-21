import Foundation
import XCTest
@testable import StudioHost

final class BenchmarkTests: XCTestCase {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let runtime = "com.apple.CoreSimulator.SimRuntime.iOS-27-0"
    let id = UUID().uuidString
    let other = UUID().uuidString
    var folder: URL { root.appendingPathComponent("output") }
    var lease: URL { folder.appendingPathComponent("lease.json") }
    var job: Benchmark { Benchmark(folder: folder, execute: fake, sleep: { _ in }) }
    var calls = [[String]]()
    var deviceName: String?
    var failures = Set<String>()
    var skipMarker = false

    override func setUpWithError() throws {
        try FileManager.default.createDirectory(at: root.appendingPathComponent("Documents"), withIntermediateDirectories: true)
        let data = try PropertyListSerialization.data(fromPropertyList: [
            "CFBundleIdentifier": "org.meridianair.BookingLab",
            "CFBundleSupportedPlatforms": ["iPhoneSimulator"]
        ], format: .binary, options: 0)
        try data.write(to: root.appendingPathComponent("Info.plist"))
    }

    override func tearDownWithError() throws { try FileManager.default.removeItem(at: root) }

    func fake(_ tool: String, _ args: [String]) throws -> String {
        calls.append(args)
        if args.count > 1, failures.contains(args[1]) { throw Failure("Injected fault") }
        if tool == "/meter" { XCTAssertEqual(args, ["measure", id]); return "fixture" }
        if tool != "/usr/bin/xcrun" { return "fixture" }
        switch args[1] {
        case "create": deviceName = args[2]; return id
        case "list":
            var devices = [["name": "Personal", "udid": other]]
            if let deviceName { devices.append(["name": deviceName, "udid": id]) }
            let data = try JSONSerialization.data(withJSONObject: ["devices": [runtime: devices]])
            return String(decoding: data, as: UTF8.self)
        case "delete": XCTAssertEqual(args[2], id); deviceName = nil
        case "get_app_container": return root.path
        case "launch" where !skipMarker:
            let stage = args.last == "--lose-reply" ? "unknown" : "confirmed"
            try stage.write(to: root.appendingPathComponent("Documents/lab-stage.txt"), atomically: true, encoding: .utf8)
        case "io":
            try Data([137, 80, 78, 71, 13, 10, 26, 10]).write(to: URL(fileURLWithPath: args[4]))
        default: break
        }
        return ""
    }

    func testRecoveryTraceAndMeasurements() throws {
        try job.run(runtime: runtime, app: root, meter: "/meter")
        XCTAssertNil(deviceName)
        XCTAssertFalse(FileManager.default.fileExists(atPath: lease.path))
        let data = try Data(contentsOf: folder.appendingPathComponent("report.json"))
        let report = try JSONDecoder().decode([String: String].self, from: data)
        XCTAssertEqual(report["confirmedFootprintRaw"], "fixture")
        XCTAssertEqual(report["unknownFootprintRaw"], "fixture")
        XCTAssertEqual(calls.filter { $0[0] == "simctl" }.map { $0[1] }, [
            "create", "list", "bootstatus", "install", "get_app_container", "launch", "io",
            "terminate", "launch", "io", "list", "delete", "list"
        ])
        XCTAssertThrowsError(try job.run(runtime: runtime, app: root, meter: nil))
    }

    func testStalledStoryDeletesOnlyOwnedDevice() {
        skipMarker = true
        XCTAssertThrowsError(try job.run(runtime: runtime, app: root, meter: nil))
        XCTAssertEqual(calls.filter { $0.count > 1 && $0[1] == "delete" }, [["simctl", "delete", id]])
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("report.json").path))
    }

    func testFailedCleanupIsRecoverable() throws {
        failures = ["install", "delete"]
        XCTAssertThrowsError(try job.run(runtime: runtime, app: root, meter: nil))
        XCTAssertTrue(FileManager.default.fileExists(atPath: lease.path))
        failures.removeAll()
        try job.recover()
        XCTAssertNil(deviceName)
    }

    func testRenamedDeviceIsNeverDeleted() {
        failures = ["bootstatus", "list"]
        XCTAssertThrowsError(try job.run(runtime: runtime, app: root, meter: nil))
        failures.removeAll()
        deviceName = "Personal"
        XCTAssertThrowsError(try job.recover())
        XCTAssertFalse(calls.contains { $0[1] == "delete" })
    }

    func testInterruptedCreateUsesExactLeaseToken() throws {
        failures = ["create"]
        XCTAssertThrowsError(try job.run(runtime: runtime, app: root, meter: nil))
        deviceName = try XCTUnwrap(calls.first?[2])
        try job.recover()
        XCTAssertNil(deviceName)
    }
}
