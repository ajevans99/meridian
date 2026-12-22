#if DEBUG
import Foundation

struct StudioFrame: Codable, Equatable, Sendable {
    let message: StudioMessage
    let screen: Screen
    let primary: Intent?
    let authority: String
}

struct StudioReply: Codable, Sendable {
    let source: StudioMessage
    let reply: Reply

    func checked(for previous: StudioMessage, request: Request) throws -> Reply {
        guard source == previous, reply.id == request.id else { throw StoreFailure.read }
        return reply
    }
}

extension SessionHost {
    // One persisted transition per controller barrier, even for an immediate reply.
    func advance(_ input: String) throws -> Screen {
        let screen: Screen = try decode(transition(snapshot: store.load() ?? "", action: input))
        guard screen.stage != .unsupported else { throw StoreFailure.read }
        try commit(screen)
        return screen
    }
}

actor Studio {
    let directory: URL
    let session: String
    private var busy = false

    init(directory: URL, session: String) {
        self.directory = directory
        self.session = session
    }

    func step(_ message: StudioMessage) async throws -> StudioFrame {
        guard !busy else { throw StoreFailure.write }
        busy = true
        defer { busy = false }
        func db(_ name: String) -> SnapshotStore {
            SnapshotStore(url: directory.appendingPathComponent(name + ".sqlite"))
        }
        let cursor = db("cursor")
        let previous: StudioFrame? = try cursor.load().map { try decode($0) }
        guard message.accepts(session: session, after: previous?.message.sequence ?? 0),
              previous == nil || previous?.message.session == session else { throw StoreFailure.read }

        // Rewind forks into clean stores. At selection the World is still empty.
        let branch = message.generation == 3 ? "fork" : "baseline"
        let client = db(branch)
        let world = db(branch + "-world")
        let transport = WorldTransport(server: world)
        let host = SessionHost(store: client, transport: transport)
        let checkpoint = db("selected")
        let mailbox = db("mailbox")
        let screen: Screen
        switch message.action {
        case .select:
            screen = try await host.advance(json(Command(intent: .select)))
            guard try world.load() == nil else { throw StoreFailure.read }
            try checkpoint.save(json(StudioFrame(message: message, screen: screen,
                                                primary: screen.stage.primary?.intent, authority: "")))
        case .buy:
            screen = try await host.advance(json(Command(intent: .buy)))
        case .restore:
            screen = try await host.advance(json(Command(intent: .resume)))
        case .lose, .deliver:
            guard let previous, let request = previous.screen.effect,
                  let wire = try mailbox.load() else { throw StoreFailure.read }
            let pending: StudioReply = try decode(wire)
            let reply = try pending.checked(for: previous.message, request: request)
            let input = try message.action == .lose ? json(Command(intent: .lost)) : json(reply)
            screen = try await host.advance(input)
        case .rewind:
            guard let wire = try checkpoint.load() else { throw StoreFailure.read }
            let saved: StudioFrame = try decode(wire)
            guard saved.message.accepts(session: session, after: 0),
                  saved.authority.isEmpty, try world.load() == nil else { throw StoreFailure.read }
            screen = saved.screen
            try await host.commit(screen)
        }
        if let request = screen.effect {
            let pending = StudioReply(source: message, reply: try transport.dispatch(request))
            try mailbox.save(json(pending))
        }
        let frame = StudioFrame(message: message, screen: screen, primary: screen.stage.primary?.intent,
                                authority: try world.load() ?? "")
        try cursor.save(json(frame))
        return frame
    }
}
#endif
