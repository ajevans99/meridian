import Foundation
#if canImport(MeridianClient)
import MeridianClient
#endif

func json<T: Encodable>(_ value: T) throws -> String {
    String(decoding: try JSONEncoder().encode(value), as: UTF8.self)
}

func decode<T: Decodable>(_ value: String) throws -> T {
    try JSONDecoder().decode(T.self, from: Data(value.utf8))
}

struct Command: Encodable {
    let version = 1
    let intent: Intent
}

protocol BookingTransport: Sendable {
    var returningAccount: Bool { get }
    func dispatch(_ request: Request) throws -> Reply
}

enum Checkpoint: CaseIterable, Error {
    case beforePersist, persisted, beforeDispatch, dispatched, beforeResponse, received
    case beforeApply, applied, beforeReplyPersist, saved
}

/// A single actor serializes SQLite and the synchronous in-process test adapter.
/// Every new action starts from committed state, including after a relaunch.
actor SessionHost {
    let store: SnapshotStore
    let transport: any BookingTransport

    // Observe committed transitions, including intermediate pending screens.
    private let onPersist: (@Sendable (Screen) -> Void)?

    init(store: SnapshotStore, transport: any BookingTransport,
         onPersist: (@Sendable (Screen) -> Void)? = nil) {
        self.store = store
        self.transport = transport
        self.onPersist = onPersist
    }

    func commit(_ screen: Screen) throws {
        try store.save(screen.snapshot)
        onPersist?(screen)
    }

    func send(_ intent: Intent, loseReply: Bool = false, interrupt: Checkpoint? = nil) throws -> Screen {
        func stop(_ boundary: Checkpoint) throws {
            if interrupt == boundary { throw boundary }
        }
        let prior = try store.load() ?? ""
        let returning = prior.isEmpty && intent == .resume && transport.returningAccount
        let command = Command(intent: returning ? .localLoss : intent)
        var screen: Screen = try decode(transition(snapshot: prior, action: json(command)))
        try stop(.beforePersist)
        // An incompatible future snapshot must survive an attempted restore.
        guard screen.stage != .unsupported else { return screen }
        try commit(screen)
        try stop(.persisted)
        for _ in 0..<3 {
            guard let request = screen.effect else { return screen }
            try stop(.beforeDispatch)
            let reply = try transport.dispatch(request)
            try stop(.dispatched)
            try stop(.beforeResponse)
            let action = try loseReply ? json(Command(intent: .lost)) : json(reply)
            try stop(.received)
            try stop(.beforeApply)
            screen = try decode(transition(snapshot: screen.snapshot, action: action))
            try stop(.applied)
            guard screen.stage != .unsupported else { return screen }
            try stop(.beforeReplyPersist)
            try commit(screen)
            try stop(.saved)
            if loseReply { return screen }
        }
        throw StoreFailure.write
    }
}
