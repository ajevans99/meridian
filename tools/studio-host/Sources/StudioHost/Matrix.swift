import Foundation

struct Configuration: Codable {
    let version: Int
    let runtime, verifiedRuntime, app, simslim, python, probe, profile: String
    let repetitions: Int
    let ciOverlap, network: String
}

protocol Probe {
    func send(_ phase: String) throws
    func close()
}

// A single foreground child owns sampling, browser and UI automation. EOF ends the session.
final class LocalProbe: Probe {
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()

    init(_ trial: Trial, _ id: String, _ folder: URL, _ container: String) throws {
        process.executableURL = URL(fileURLWithPath: trial.config.python)
        process.arguments = [trial.config.probe, id, folder.path, container, trial.config.simslim, trial.stream]
        process.standardInput = input
        process.standardOutput = output
        try process.run()
    }

    func send(_ phase: String) throws {
        try input.fileHandleForWriting.write(contentsOf: Data((phase + "\n").utf8))
        var descriptor = pollfd(fd: output.fileHandleForReading.fileDescriptor, events: Int16(POLLIN), revents: 0)
        guard poll(&descriptor, 1, 300_000) > 0,
              output.fileHandleForReading.availableData == Data("ok\n".utf8) else {
            throw Failure("Probe failed during " + phase)
        }
    }

    func close() {
        try? input.fileHandleForWriting.close()
        for _ in 0..<100 where process.isRunning { Thread.sleep(forTimeInterval: 0.1) }
        if process.isRunning { process.terminate() }
        process.waitUntilExit()
    }
}

typealias ProbeFactory = (Trial, String, URL, String) throws -> any Probe

struct Trial {
    let config: Configuration
    let profileFile: URL
    let profile, stream: String
    let factory: ProbeFactory

    func open(_ id: String, _ folder: URL, _ container: String) throws -> any Probe {
        try factory(self, id, folder, container)
    }
}

struct Evidence: Decodable {
    struct State: Decodable, Equatable {
        let snapshot, accessibility: String
        let actions: [String]
    }
    let unknown, confirmed, restored: State
    let keyboard, background, terminated, resumed, recovered: Bool
    let warmMs: [Double]
    struct Resources: Decodable {
        let samples, peakBytes, peakHelperBytes, swapDeltaBytes: Int
    }
    struct Interval: Decodable {
        let ms, bps: Double
        let frames, dropped, bytes: Int
        var valid: Bool { ms > 0 && bps > 0 && frames > 0 && dropped >= 0 && bytes > 0 }
    }
    struct Latency: Decodable {
        let count: Int
        let p50, p95: Double
    }
    let resources: Resources
    let firstUsableMs: Double?
    let idle, active: Interval?
    let inputToVisible: Latency?
    let stream: Bool

    func validate(streaming: Bool) throws {
        guard stream == streaming, resources.samples >= 4, resources.peakBytes > 0,
              resources.peakHelperBytes > 0, warmMs.count == 10
        else { throw Failure("Incomplete measurement") }
        if streaming {
            guard let idle, idle.valid, idle.ms >= 60_000, active?.valid == true,
                  let firstUsableMs, firstUsableMs > 0, let inputToVisible,
                  inputToVisible.count == warmMs.count, inputToVisible.p50 > 0,
                  inputToVisible.p95 >= inputToVisible.p50
            else { throw Failure("Incomplete browser evidence") }
        }
    }

    func differences(from reference: Evidence) -> [String] {
        var failures = [String]()
        for (stage, actual, stock) in [
            ("unknown", unknown, reference.unknown), ("confirmed", confirmed, reference.confirmed), ("restored", restored, reference.restored)
        ] {
            if actual.snapshot.isEmpty || actual.snapshot != stock.snapshot { failures.append(stage + ".snapshot") }
            if actual.actions.isEmpty || actual.actions != stock.actions { failures.append(stage + ".actions") }
            if actual.accessibility.isEmpty || actual.accessibility != stock.accessibility {
                failures.append(stage + ".accessibility")
            }
        }
        for (name, passed) in [("keyboard", keyboard), ("background", background),
                               ("terminated", terminated), ("resumed", resumed), ("recovered", recovered)] {
            if !passed { failures.append(name) }
        }
        if warmMs.isEmpty || warmMs.contains(where: { $0 <= 0 }) { failures.append("warm") }
        return failures
    }
}

struct Matrix {
    let job: Benchmark
    var factory: ProbeFactory = LocalProbe.init

    func run(_ config: Configuration) throws {
        guard config.version == 1, (2...100).contains(config.repetitions),
              config.runtime == config.verifiedRuntime,
              !config.ciOverlap.isEmpty, !config.network.isEmpty,
              [config.app, config.simslim, config.python, config.probe, config.profile].allSatisfy({ $0.hasPrefix("/") })
        else { throw Failure("Invalid matrix configuration or unverified slim runtime") }

        let root = job.folder
        let manager = FileManager.default
        try manager.createDirectory(at: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        let profile = root.appendingPathComponent("profile.json")
        try Data(contentsOf: URL(fileURLWithPath: config.profile)).write(to: profile, options: .withoutOverwriting)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(config).write(to: root.appendingPathComponent("config.json"))
        func pins() throws -> [String: String] {
            let identity = try job.execute(config.python, [config.probe, "identity", config.app, config.simslim, profile.path, config.runtime])
            return ["tools": identity, "xcode": try job.execute("/usr/bin/xcodebuild", ["-version"])]
        }
        let initial = try pins()
        try encoder.encode(initial).write(to: root.appendingPathComponent("pins.json"))
        var reference = [String: Evidence]()
        var results = [[String: String]]()
        let cells = [("stock", "off"), ("stock", "on"), ("slim", "off"), ("slim", "on")]
        for round in 0..<config.repetitions {
            for (profileName, stream) in round.isMultiple(of: 2) ? cells : Array(cells.reversed()) {
                guard try pins() == initial else { throw Failure("Benchmark inputs changed") }
                let name = "\(round + 1)-\(profileName)-\(stream)"
                let run = Benchmark(folder: root.appendingPathComponent(name), execute: job.execute, sleep: job.sleep)
                let trial = Trial(config: config, profileFile: profile, profile: profileName, stream: stream, factory: factory)
                try run.run(runtime: config.runtime, app: URL(fileURLWithPath: config.app), meter: nil, trial: trial)
                let evidence = try JSONDecoder().decode(Evidence.self, from: Data(contentsOf: run.folder.appendingPathComponent("evidence.json")))
                try evidence.validate(streaming: stream == "on")
                if profileName == "stock", reference[stream] == nil { reference[stream] = evidence }
                guard let stock = reference[stream] else { throw Failure("Missing stock reference") }
                let failures = evidence.differences(from: stock)
                results.append(["cell": name, "reference": "1-stock-" + stream,
                                "parity": failures.isEmpty ? "pass" : failures.joined(separator: ",")])
                try encoder.encode(results).write(to: root.appendingPathComponent("matrix.json"), options: .atomic)
                guard failures.isEmpty else { throw Failure("Slim disabled: parity failure in " + name) }
            }
        }
        guard try pins() == initial else { throw Failure("Benchmark inputs changed") }
        try Data("complete\n".utf8).write(to: root.appendingPathComponent("COMPLETE"))
    }
}
