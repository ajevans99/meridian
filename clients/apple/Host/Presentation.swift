/// Hand-authored copy is deliberately exhaustive. A new Rust stage needs a
/// presentation decision before either the fixture runner or app will build.
extension Stage {
    var summary: String {
        switch self {
        case .browsing: "Choose a seat"
        case .selected: "Seat selected. Your purchase has not been sent."
        case .pending: "Checking your booking"
        case .unknown: "Reply lost. Check your existing order before trying again."
        case .confirmed: "Your booking is confirmed"
        case .offline: "You’re offline. Reconnect to check your booking."
        case .expired: "Your hold expired"
        case .declined: "Payment was declined"
        case .stale: "This offer has changed"
        case .conflict: "Another traveler booked this seat"
        case .unsupported: "This session needs a newer app. You can recover your order."
        case .reauthenticate: "Local drafts may be lost. Sign in again to recover your order."
        }
    }

    var primary: (title: String, intent: Intent)? {
        switch self {
        case .browsing, .expired, .declined, .stale: ("Select 12A", .select)
        case .selected: ("Book 12A", .buy)
        case .pending, .offline, .unknown: ("Check order", .resume)
        case .unsupported: ("Recover account", .localLoss)
        case .reauthenticate: ("Sign in to demo account", .signIn)
        case .confirmed, .conflict: nil
        }
    }
}
