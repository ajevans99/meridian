import Foundation

@main
struct HostTests {
    // Test executable only. No inspector endpoint is linked into the app.
    struct Step: Decodable {
        let intent: Intent
        let dropReply: Bool
        let restart: Bool
    }

    static func inspect(in base: URL) async throws {
        let steps = try JSONDecoder().decode([Step].self, from: FileHandle.standardInput.readDataToEndOfFile())
        let local = SnapshotStore(url: base.appendingPathComponent("client"))
        let world = SnapshotStore(url: base.appendingPathComponent("world"))
        func launch() -> SessionHost {
            SessionHost(store: local, transport: WorldTransport(server: world)) { screen in
                // Screen contains only generated Codable fields, including string IDs.
                struct Frame: Encodable {
                    let screen: Screen
                    let primary: Intent?
                }
                let frame = Frame(screen: screen, primary: screen.stage.primary?.intent)
                do { print(try json(frame)) } catch { fatalError("Cannot encode inspection frame") }
            }
        }
        var host = launch()
        for step in steps {
            if step.restart { host = launch() }
            _ = try await host.send(step.intent, loseReply: step.dropReply)
        }
    }

    static func main() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }

        if CommandLine.arguments.count == 4, CommandLine.arguments[1] == "--linked" {
            let studio = Studio(directory: URL(fileURLWithPath: CommandLine.arguments[2]),
                                session: CommandLine.arguments[3])
            do {
                let message = try JSONDecoder().decode(StudioMessage.self, from: FileHandle.standardInput.readDataToEndOfFile())
                print(try await json(studio.step(message)))
            } catch {
                print("null")
            }
            return
        }

        if CommandLine.arguments.dropFirst() == ["--studio"] {
            try await inspect(in: base)
            return
        }

        // Compare the full ordered state/effect trace, including the moment
        // after the remote commit but before the simulated lost response.
        var trace: [Screen] = []
        var wire: [String] = []
        var server = ""
        func step(_ action: String) throws -> Screen {
            let text = transition(snapshot: trace.last?.snapshot ?? "", action: action)
            let output: Screen = try decode(text)
            wire.append(text)
            trace.append(output)
            return output
        }
        for intent in [Intent.select, .buy, .lost, .resume] {
            let screen = try step(json(Command(intent: intent)))
            if let request = screen.effect {
                let result: LabResult = try decode(simulate(server: server, request: json(request)))
                server = result.server
                if intent == .resume { _ = try step(json(result.reply)) }
            }
        }
        guard trace.last?.stage == .confirmed else { fatalError("unconfirmed native trace") }
        // Codable would omit null optional effects on re-encoding. Retain
        // the exact decoded Rust JSON rows for parity across all three hosts.
        print("[" + wire.joined(separator: ",") + "]")
        for invalid in [#"{"version":2,"id":"1","result":"confirmed"}"#,
                        #"{"version":1,"id":"18446744073709551616","result":"confirmed"}"#] {
            let decoded: Reply? = try? decode(invalid)
            precondition(decoded == nil)
        }

        for point in Checkpoint.allCases {
            let key = String(describing: point)
            let local = SnapshotStore(url: base.appendingPathComponent(key))
            let remote = SnapshotStore(url: base.appendingPathComponent(key + "-world"))
            func restart() -> SessionHost {
                SessionHost(store: local, transport: WorldTransport(server: remote))
            }
            _ = try await restart().send(.select)
            do {
                _ = try await restart().send(.buy, interrupt: point)
                fatalError("missed interruption")
            } catch let error as Checkpoint { precondition(error == point) }
            var restored = try await restart().send(.resume)
            if point == .beforePersist {
                precondition(restored.stage == .selected && restored.draft == "12A")
                restored = try await restart().send(.buy)
            }
            precondition(restored.stage == .confirmed && restored.effect == nil)
            let actual = try remote.load()
            precondition(actual == server, "unexpected authority outcome at \(key)")
        }

        let local = SnapshotStore(url: base.appendingPathComponent("client"))
        let remote = SnapshotStore(url: base.appendingPathComponent("world"))
        func relaunch() -> SessionHost {
            SessionHost(store: local, transport: WorldTransport(server: remote))
        }
        _ = try await relaunch().send(.select)
        let lost = try await relaunch().send(.buy, loseReply: true)
        precondition(lost.stage == .unknown)
        let resumed = try await relaunch().send(.resume)
        precondition(resumed.stage == .confirmed)
        try FileManager.default.removeItem(at: local.url)
        let auth = try await relaunch().send(.resume)
        precondition(auth.stage == .reauthenticate)
        let result = try await relaunch().send(.signIn)
        precondition(result.stage == .confirmed)
        try local.save(#"{"version":1,"seat":"12A"}"#)
        let migrated = try await relaunch().send(.resume)
        precondition(migrated.stage == .selected && migrated.draft == "12A")
        try local.save(#"{"version":999}"#)
        let unsafe = try await relaunch().send(.resume)
        let retained = try local.load()
        precondition(unsafe.stage == .unsupported && retained == #"{"version":999}"#)
        try FileManager.default.removeItem(at: local.url)
        try remote.save("remote")
        _ = try await relaunch().send(.select)
        let conflict = try await relaunch().send(.buy)
        precondition(conflict.stage == .conflict)
    }
}
