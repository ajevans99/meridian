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

private final class FakeProbe: Probe {
    let folder: URL
    let stream: Bool
    let fault: String?
    var phases = [String]()
    var closed = false

    init(_ folder: URL, _ stream: Bool, _ fault: String?) {
        self.folder = folder
        self.stream = stream
        self.fault = fault
    }

    func send(_ phase: String) throws {
        phases.append(phase)
        if phase == fault { throw Failure("Probe failed") }
        guard phase == "finish" else { return }
        let state: [String: Any] = ["snapshot": "fixture", "actions": ["check"], "accessibility": "fixture"]
        var evidence: [String: Any] = ["unknown": state, "confirmed": state, "restored": state,
                                       "warmMs": Array(repeating: 2.5, count: 10), "stream": stream]
        evidence["resources"] = ["samples": 80, "peakBytes": 200, "peakHelperBytes": 60, "swapDeltaBytes": -2]
        if stream {
            evidence["firstUsableMs"] = 10
            let interval = ["ms": 60001, "frames": 10, "bytes": 100, "bps": 13, "dropped": 1]
            if fault != "idle" { evidence["idle"] = interval }
            evidence["active"] = interval
            evidence["inputToVisible"] = ["count": 10, "p50": 45, "p95": 99]
        }
        for key in ["keyboard", "background", "terminated", "resumed", "recovered"] {
            evidence[key] = fault != key
        }
        if fault == "snapshot" {
            evidence["unknown"] = state.merging(["snapshot": "different"]) { _, new in new }
        }
        try JSONSerialization.data(withJSONObject: evidence).write(to: folder.appendingPathComponent("evidence.json"))
    }

    func close() { closed = true }
}

extension BenchmarkTests {
    private func config(verified: String? = nil) throws -> Configuration {
        let profile = root.appendingPathComponent("slim.json")
        try Data("{}".utf8).write(to: profile)
        return Configuration(version: 1, runtime: runtime, verifiedRuntime: verified ?? runtime, app: root.path,
                             simslim: "/slim", python: "/python", probe: "/probe", profile: profile.path,
                             repetitions: 2, ciOverlap: "none", network: "loopback")
    }

    func testCounterbalancedMatrixAndProbeLifecycle() throws {
        var probes = [FakeProbe]()
        let matrix = Matrix(job: job) { trial, device, path, _ in
            XCTAssertEqual(device, self.id)
            let probe = FakeProbe(path, trial.stream == "on", nil)
            probes.append(probe)
            return probe
        }
        try matrix.run(config())
        XCTAssertEqual(probes.map { $0.folder.lastPathComponent }, [
            "1-stock-off", "1-stock-on", "1-slim-off", "1-slim-on",
            "2-slim-on", "2-slim-off", "2-stock-on", "2-stock-off"
        ])
        for probe in probes {
            XCTAssertTrue(probe.closed)
            XCTAssertEqual(probe.phases, ["ready", "launch-unknown", "marker-unknown", "unknown", "terminated",
                                          "launch-confirmed", "marker-confirmed", "confirmed", "finish"])
        }
        XCTAssertEqual(Set(calls.filter { $0.starts(with: ["simctl", "create"]) }.map { $0[2] }).count, 8)
        XCTAssertEqual(calls.filter { $0 == ["simctl", "delete", id] }.count, 8)
        for action in ["on", "verify"] {
            let expected = [action, id, "--profile", folder.appendingPathComponent("profile.json").path]
            XCTAssertEqual(calls.filter { $0 == expected }.count, 4)
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("COMPLETE").path))
    }

    func testUnverifiedRuntimeRejectedBeforeDeviceCreation() throws {
        XCTAssertThrowsError(try Matrix(job: job).run(config(verified: "another-runtime")))
        XCTAssertTrue(calls.isEmpty)
    }

    func testSlimDriftDisablesFurtherRuns() throws {
        let matrix = Matrix(job: job) { trial, _, path, _ in
            FakeProbe(path, trial.stream == "on", trial.profile == "slim" ? "snapshot" : nil)
        }
        XCTAssertThrowsError(try matrix.run(config()))
        let report = try String(contentsOf: folder.appendingPathComponent("matrix.json"), encoding: .utf8)
        XCTAssertTrue(report.contains("unknown.snapshot"))
        XCTAssertEqual(calls.filter { $0 == ["simctl", "delete", id] }.count, 3)
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("COMPLETE").path))
    }

    func testMissingBrowserEvidenceStopsMatrix() throws {
        let matrix = Matrix(job: job) { trial, _, path, _ in FakeProbe(path, trial.stream == "on", "idle") }
        XCTAssertThrowsError(try matrix.run(config()))
        XCTAssertNil(deviceName)
        XCTAssertEqual(calls.filter { $0 == ["simctl", "delete", id] }.count, 2)
    }

    func testKeyboardFailureCannotBeBaseline() throws {
        let matrix = Matrix(job: job) { _, _, path, _ in FakeProbe(path, false, "keyboard") }
        XCTAssertThrowsError(try matrix.run(config()))
        XCTAssertNil(deviceName)
        XCTAssertEqual(calls.filter { $0 == ["simctl", "delete", id] }.count, 1)
    }

    func testProbeFailureClosesBeforeReleasing() throws {
        var probe: FakeProbe?
        let matrix = Matrix(job: job) { _, _, path, _ in
            let failing = FakeProbe(path, false, "unknown")
            probe = failing
            return failing
        }
        XCTAssertThrowsError(try matrix.run(config()))
        XCTAssertTrue(try XCTUnwrap(probe).closed)
        XCTAssertNil(deviceName)
    }
}
