import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

private struct Lease: Codable {
    let token: UUID
    var device: UUID?
    var name: String { "MeridianStudio-" + token.uuidString }
}

private struct Inventory: Decodable {
    struct Device: Decodable {
        let name: String
        let udid: UUID
    }
    let devices: [String: [Device]]
}

struct Benchmark {
    let folder: URL
    let execute: (String, [String]) throws -> String
    var sleep: (TimeInterval) -> Void = Thread.sleep(forTimeInterval:)
    private var leaseFile: URL { folder.appendingPathComponent("lease.json") }
    private let bundle = "org.meridianair.BookingLab"
    private let model = "com.apple.CoreSimulator.SimDeviceType.iPhone-16"

    @discardableResult
    private func sim(_ args: String...) throws -> String {
        try execute("/usr/bin/xcrun", ["simctl"] + args)
    }

    // Keep a lock across lease rewrites. A second invocation must never reap a live run.
    private func locked(_ body: () throws -> Void) throws {
        let fd = open(folder.appendingPathComponent("run.lock").path, O_CREAT | O_RDWR | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { throw Failure("Cannot open benchmark lock") }
        defer { _ = close(fd) }
        guard lockf(fd, F_TLOCK, 0) == 0 else { throw Failure("Benchmark still running") }
        try body()
    }

    private func inventory() throws -> [Inventory.Device] {
        let listing = try sim("list", "devices", "-j")
        return try JSONDecoder().decode(Inventory.self, from: Data(listing.utf8))
            .devices.values.flatMap { $0 }
    }

    private func release(_ lease: Lease) throws {
        let all = try inventory()
        let matches = all.filter { $0.name == lease.name }
        // An interrupted create can leave only the random token on disk.
        if let id = lease.device, all.contains(where: { $0.udid == id && $0.name != lease.name }) {
            throw Failure("Device name changed. Refusing cleanup")
        }
        if let candidate = matches.first {
            guard matches.count == 1, lease.device == nil || lease.device == candidate.udid else {
                throw Failure("Ambiguous simulator ownership")
            }
            try sim("delete", candidate.udid.uuidString)
            guard try !inventory().contains(where: { $0.udid == candidate.udid }) else {
                throw Failure("Simulator still present after deletion")
            }
        }
        try FileManager.default.removeItem(at: leaseFile)
    }

    func recover() throws {
        try locked {
            let lease = try JSONDecoder().decode(Lease.self, from: Data(contentsOf: leaseFile))
            try release(lease)
        }
    }

    private struct BundleInfo: Decodable {
        let CFBundleIdentifier: String
        let CFBundleSupportedPlatforms: [String]
    }

    func run(runtime: String, app: URL, meter: String?, trial: Trial? = nil) throws {
        let data = try Data(contentsOf: app.appendingPathComponent("Info.plist"))
        let info = try PropertyListDecoder().decode(BundleInfo.self, from: data)
        guard runtime.hasPrefix("com.apple.CoreSimulator.SimRuntime.iOS-"),
              info.CFBundleIdentifier == bundle,
              info.CFBundleSupportedPlatforms == ["iPhoneSimulator"]
        else { throw Failure("Expected an iOS runtime identifier and Booking Lab simulator build") }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false,
                                               attributes: [.posixPermissions: 0o700])
        try locked {
            var lease = Lease(token: UUID())
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            try encoder.encode(lease).write(to: leaseFile, options: .atomic)
            // Do not guess a deletion target if create fails or emits malformed output.
            let result = try sim("create", lease.name, model, runtime)
            guard let device = UUID(uuidString: result) else { throw Failure("Invalid create response") }
            lease.device = device
            let report: [String: String]
            do {
                try encoder.encode(lease).write(to: leaseFile, options: .atomic)
                let matches = try inventory().filter { $0.udid == device || $0.name == lease.name }
                guard matches.count == 1, matches[0].udid == device, matches[0].name == lease.name else {
                    throw Failure("Created simulator did not match lease")
                }
                report = try measure(device.uuidString, runtime, app, meter, trial)
            } catch {
                do { try release(lease) }
                catch let cleanup { throw Failure("\(error). Cleanup also failed: \(cleanup)") }
                throw error
            }
            try release(lease)
            try encoder.encode(report).write(to: folder.appendingPathComponent("report.json"), options: .atomic)
        }
    }

    private func measure(_ id: String, _ runtime: String, _ app: URL, _ meter: String?, _ trial: Trial?) throws -> [String: String] {
        var report = [
            "udid": id, "profile": trial?.profile ?? "stock", "stream": trial?.stream ?? "off", "runtime": runtime, "model": model,
            "xcode": try execute("/usr/bin/xcodebuild", ["-version"]),
            "swapBeforeBoot": try execute("/usr/sbin/sysctl", ["vm.swapusage"]),
        ]
        let boot = ContinuousClock.now
        if let trial, trial.profile == "slim" {
            _ = try execute(trial.config.simslim, ["on", id, "--profile", trial.profileFile.path])
        }
        try sim("bootstatus", id, "-b")
        report["bootDuration"] = boot.duration(to: .now).description
        if let trial, trial.profile == "slim" {
            _ = try execute(trial.config.simslim, ["verify", id, "--profile", trial.profileFile.path])
        }
        try sim("install", id, app.path)
        let container = try sim("get_app_container", id, bundle, "data")
        guard container.hasPrefix("/") else { throw Failure("Invalid simulator container") }
        let marker = URL(fileURLWithPath: container).appendingPathComponent("Documents/lab-stage.txt")
        let probe = try trial?.open(id, folder, container)
        defer { probe?.close() }
        try probe?.send("ready")
        for stage in ["unknown", "confirmed"] {
            try probe?.send("launch-" + stage)
            let start = ContinuousClock.now
            if stage == "unknown" {
                try sim("launch", id, bundle, "--record", "--lose-reply")
            } else {
                try sim("launch", id, bundle, "--record")
            }
            for _ in 0..<180 {
                if (try? String(contentsOf: marker, encoding: .utf8)) == stage { break }
                sleep(0.25)
            }
            report[stage + "TimeToMarker"] = start.duration(to: .now).description
            try probe?.send("marker-" + stage)
            sleep(2)
            guard try String(contentsOf: marker, encoding: .utf8) == stage else {
                throw Failure("Missing stable stage " + stage)
            }
            let frame = folder.appendingPathComponent(stage + ".png")
            try sim("io", id, "screenshot", frame.path)
            guard try Data(contentsOf: frame).starts(with: [137, 80, 78, 71, 13, 10, 26, 10]) else {
                throw Failure("Missing PNG capture")
            }
            try probe?.send(stage)
            if let meter {
                report[stage + "FootprintRaw"] = try execute(meter, ["measure", id])
            }
            report[stage + "Swap"] = try execute("/usr/sbin/sysctl", ["vm.swapusage"])
            if stage == "unknown" {
                try sim("terminate", id, bundle)
                try probe?.send("terminated")
            }
        }
        try probe?.send("finish")
        return report
    }
}
