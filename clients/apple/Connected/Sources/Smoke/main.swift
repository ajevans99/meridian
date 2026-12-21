import Connected
import Foundation

@main struct Smoke {
    static func main() async throws {
        let args = CommandLine.arguments
        guard args.count == 4, let port = UInt16(args[2]) else {
            fatalError("Use connected-smoke start|resume PORT JOURNAL")
        }
        let session = BookingSession(port: port, journal: URL(fileURLWithPath: args[3]))
        switch args[1] {
        case "start":
            let reservation = try await session.reserve()
            do {
                _ = try await session.checkout(reservation: reservation)
                fatalError("Expected a simulated disconnect before the checkout response")
            } catch BookingError.interrupted {
                print("Lost checkout response for booking \(reservation.booking). Resume from disk.")
            }
        case "resume":
            let receipt = try await session.resume()
            for _ in 0..<100 {
                let current = try await session.current(receipt)
                switch current.status.order {
                case .confirmed:
                    print("Recovered checkout by ID. Booking \(current.booking) confirmed at revision \(current.revision).")
                    return
                case .cancelled: fatalError("The authority cancelled checkout")
                case .pendingAuth, .pendingCapture, .paymentReview, nil:
                    try await Task.sleep(for: .milliseconds(100))
                }
            }
            fatalError("Order still unresolved after reconciliation")
        default: fatalError("Expected start or resume")
        }
    }
}
