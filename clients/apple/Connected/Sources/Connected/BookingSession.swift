import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public enum BookingError: Error, Equatable {
    case busy, existingIntent, invalidIntent, incompatibleReply
    case interrupted, unknown, unauthorized, conflict, rejected, overloaded, http(Int)
}

public struct Receipt: Decodable, Sendable {
    let version: Int
    public let id: String
    public let outcome: String
    public let booking: UInt64
    public let revision: UInt64
}

public struct Booking: Decodable, Sendable {
    public enum Hold: String, Decodable, Sendable {
        case held = "HELD", expired = "EXPIRED", released = "RELEASED"
        case consumed = "CONSUMED", authorizing = "AUTHORIZING"
    }
    public enum Order: String, Decodable, Sendable {
        case pendingAuth = "PENDING_AUTH", pendingCapture = "PENDING_CAPTURE"
        case paymentReview = "PAYMENT_REVIEW", cancelled = "CANCELLED", confirmed = "CONFIRMED"
    }
    public struct Status: Decodable, Sendable {
        public let hold: Hold?
        public let order: Order?
    }
    let version: Int
    public let booking: UInt64
    public let status: Status
    public let revision: UInt64
}

private struct Intent: Codable {
    enum Kind: String, Codable { case reserve, checkout }
    let version: Int
    let id: UUID
    let kind: Kind
    let booking: UInt64?
    let key: String?
    let seat: String?
    let price_version: Int?
    let cents: Int?

    static func reserve(id: UUID) -> Self {
        Self(version: 2, id: id, kind: .reserve, booking: nil,
             key: "DTW-SEA", seat: "12A", price_version: 1, cents: 18_000)
    }

    static func checkout(id: UUID, booking: UInt64) -> Self {
        Self(version: 2, id: id, kind: .checkout, booking: booking,
             key: nil, seat: nil, price_version: nil, cents: nil)
    }

    func bytes() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try encoder.encode(self)
    }
}

/// One synthetic demo-a session per journal. The authority alone decides booking outcomes.
public actor BookingSession {
    typealias Transport = @Sendable (URLRequest) async throws -> (Data, Int)
    private let journal: URL
    private let base: URL
    private let send: Transport
    private var busy = false

    public init(port: UInt16, journal: URL) {
        self.init(port: port, journal: journal) { request in
            let (bytes, response) = try await URLSession.shared.data(for: request)
            guard let response = response as? HTTPURLResponse else { throw BookingError.interrupted }
            return (bytes, response.statusCode)
        }
    }

    init(port: UInt16, journal: URL, send: @escaping Transport) {
        self.journal = journal
        self.base = URL(string: "http://127.0.0.1:\(port)/v2/")!
        self.send = send
    }

    private func readIntent() throws -> Intent {
        let bytes = try Data(contentsOf: journal)
        guard let intent = try? JSONDecoder().decode(Intent.self, from: bytes) else {
            throw BookingError.invalidIntent
        }
        let expected: Intent
        switch intent.kind {
        case .reserve:
            expected = .reserve(id: intent.id)
        case .checkout:
            guard let booking = intent.booking else { throw BookingError.invalidIntent }
            expected = .checkout(id: intent.id, booking: booking)
        }
        guard try expected.bytes() == bytes else { throw BookingError.invalidIntent }
        return expected
    }

    public func reserve() async throws -> Receipt {
        guard !busy else { throw BookingError.busy }
        guard !FileManager.default.fileExists(atPath: journal.path) else { throw BookingError.existingIntent }
        busy = true
        defer { busy = false }
        return try await dispatch(.reserve(id: UUID()))
    }

    public func checkout(reservation: Receipt) async throws -> Receipt {
        guard !busy else { throw BookingError.busy }
        let saved = try readIntent()
        guard saved.kind == .reserve, saved.id.uuidString == reservation.id else {
            throw BookingError.invalidIntent
        }
        busy = true
        defer { busy = false }
        return try await dispatch(.checkout(id: UUID(), booking: reservation.booking))
    }

    private func dispatch(_ intent: Intent) async throws -> Receipt {
        let start = DispatchTime.now().uptimeNanoseconds
        try intent.bytes().write(to: journal, options: .atomic)
        let file = try FileHandle(forWritingTo: journal)
        try file.synchronize()
        try file.close()
        return try await receipt(intent, posting: true, start: start)
    }

    /// A missing authoritative receipt permits an explicit retry of exactly the saved bytes.
    public func resume(retryMissing: Bool = false) async throws -> Receipt {
        guard !busy else { throw BookingError.busy }
        busy = true
        defer { busy = false }
        let intent = try readIntent()
        do {
            return try await receipt(intent, posting: false)
        } catch BookingError.unknown where retryMissing {
            return try await receipt(intent, posting: true)
        }
    }

    public func current(_ receipt: Receipt) async throws -> Booking {
        let bytes = try await request("bookings/\(receipt.booking)")
        guard let result = try? JSONDecoder().decode(Booking.self, from: bytes),
              result.version == 2, result.booking == receipt.booking,
              result.revision >= receipt.revision else { throw BookingError.incompatibleReply }
        return result
    }

    private func receipt(_ intent: Intent, posting: Bool, start: UInt64 = DispatchTime.now().uptimeNanoseconds) async throws -> Receipt {
        let id = intent.id.uuidString
        let bytes = try await request(posting ? "commands" : "commands/\(id)",
                                      post: posting ? intent : nil, start: start)
        guard let result = try? JSONDecoder().decode(Receipt.self, from: bytes),
              result.version == 2, result.id == id, result.outcome == "accepted",
              intent.booking == nil || result.booking == intent.booking else {
            throw BookingError.incompatibleReply
        }
        return result
    }

    private func request(_ path: String, post: Intent? = nil, start: UInt64 = DispatchTime.now().uptimeNanoseconds) async throws -> Data {
        var req = URLRequest(url: base.appendingPathComponent(path),
                             cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 5)
        req.setValue("Bearer demo-a", forHTTPHeaderField: "Authorization")
        if let post {
            req.httpMethod = "POST"
            req.httpBody = try post.bytes()
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue(post.id.uuidString, forHTTPHeaderField: "Idempotency-Key")
        }
        let elapsed = (DispatchTime.now().uptimeNanoseconds - start) / 1000
        req.setValue(String(elapsed), forHTTPHeaderField: "X-Meridian-Prepare-Us")
        let result: (Data, Int)
        do { result = try await send(req) }
        catch { throw BookingError.interrupted }
        switch result.1 {
        case 200: return result.0
        case 401, 403: throw BookingError.unauthorized
        case 404: throw BookingError.unknown
        case 409: throw BookingError.conflict
        case 422: throw BookingError.rejected
        case 503: throw BookingError.overloaded
        default: throw BookingError.http(result.1)
        }
    }
}
