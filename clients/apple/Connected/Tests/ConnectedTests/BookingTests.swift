import Foundation
import Testing
@testable import Connected

private func journalURL() -> URL {
    FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
}

@Test func recoveryReadsFirstThenRetriesIdenticalIntentOnlyIfRequested() async throws {
    let journal = journalURL()
    defer { try? FileManager.default.removeItem(at: journal) }
    let first = BookingSession(port: 8111, journal: journal) { request in
        let bytes = try Data(contentsOf: journal)
        #expect(bytes == request.httpBody)
        #expect(!String(decoding: bytes, as: UTF8.self).contains("demo-a"))
        throw URLError(.networkConnectionLost)
    }
    await #expect(throws: BookingError.interrupted) { try await first.reserve() }
    let saved = try Data(contentsOf: journal)
    let reopened = BookingSession(port: 8111, journal: journal) { request in
        if request.httpMethod == "GET" { return (Data(), 404) }
        #expect(saved == request.httpBody)
        let id = try #require(request.value(forHTTPHeaderField: "Idempotency-Key"))
        return (Data("""
        {"version":2,"id":"\(id)","outcome":"accepted","booking":12,"revision":1}
        """.utf8), 200)
    }
    await #expect(throws: BookingError.existingIntent) { try await reopened.reserve() }
    await #expect(throws: BookingError.unknown) { try await reopened.resume() }
    let reservation = try await reopened.resume(retryMissing: true)
    #expect(reservation.booking == 12)
}

@Test func versionMismatchBlocksNetworkAndWrongIdCannotConfirm() async throws {
    let journal = journalURL()
    defer { try? FileManager.default.removeItem(at: journal) }
    let session = BookingSession(port: 8111, journal: journal) { _ in
        (Data("""
        {"version":2,"id":"wrong","outcome":"accepted","booking":21,"revision":2}
        """.utf8), 200)
    }
    await #expect(throws: BookingError.incompatibleReply) { try await session.reserve() }
    let text = try String(contentsOf: journal, encoding: .utf8)
    try text.replacingOccurrences(of: "\"version\":2", with: "\"version\":3")
        .write(to: journal, atomically: true, encoding: .utf8)
    await #expect(throws: BookingError.invalidIntent) { try await session.resume() }
}

@Test func conflictAndOverloadStayDistinct() async throws {
    let journal = journalURL()
    defer { try? FileManager.default.removeItem(at: journal) }
    let first = BookingSession(port: 8111, journal: journal) { _ in (Data(), 503) }
    await #expect(throws: BookingError.overloaded) { try await first.reserve() }
    let reopened = BookingSession(port: 8111, journal: journal) { request in
        #expect(request.httpMethod == "GET")
        return (Data(), 409)
    }
    await #expect(throws: BookingError.conflict) { try await reopened.resume(retryMissing: true) }
}

@Test func checkoutLookupRequiresTheSameBookingAndMonotonicRevision() async throws {
    let journal = journalURL()
    defer { try? FileManager.default.removeItem(at: journal) }
    let session = BookingSession(port: 8111, journal: journal) { request in
        let id = try #require(request.value(forHTTPHeaderField: "Idempotency-Key"))
        let bytes = try Data(contentsOf: journal)
        #expect(request.httpBody == bytes)
        if String(decoding: bytes, as: UTF8.self).contains("checkout") {
            throw URLError(.networkConnectionLost)
        }
        return (Data("""
        {"version":2,"id":"\(id)","outcome":"accepted","booking":9,"revision":1}
        """.utf8), 200)
    }
    let reservation = try await session.reserve()
    await #expect(throws: BookingError.interrupted) { try await session.checkout(reservation: reservation) }
    await #expect(throws: BookingError.invalidIntent) { try await session.checkout(reservation: reservation) }
    let wrong = BookingSession(port: 8111, journal: journal) { request in
        let id = try #require(request.url?.lastPathComponent)
        return (Data("""
        {"version":2,"id":"\(id)","outcome":"accepted","booking":10,"revision":2}
        """.utf8), 200)
    }
    await #expect(throws: BookingError.incompatibleReply) { try await wrong.resume() }
    let reopened = BookingSession(port: 8111, journal: journal) { request in
        #expect(request.httpMethod == "GET")
        let url = try #require(request.url)
        if url.path == "/v2/bookings/9" {
            return (Data("""
            {"version":2,"booking":9,"revision":1,"status":{"order":"CONFIRMED","hold":"CONSUMED"}}
            """.utf8), 200)
        }
        return (Data("""
        {"version":2,"id":"\(url.lastPathComponent)","outcome":"accepted","booking":9,"revision":2}
        """.utf8), 200)
    }
    let receipt = try await reopened.resume()
    #expect(receipt.id != reservation.id)
    await #expect(throws: BookingError.incompatibleReply) { try await reopened.current(receipt) }
}
