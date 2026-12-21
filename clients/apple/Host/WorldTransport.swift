import Foundation
#if canImport(MeridianLab)
import MeridianLab
#endif

/// Development build only. The World state lives outside the client database
/// so a test can lose the client entirely while retaining an authoritative sale.
struct WorldTransport: BookingTransport {
    let server: SnapshotStore

    // This test account survives a client-only wipe. Connected builds would
    // receive account continuity from the signed-in identity provider.
    var returningAccount: Bool { FileManager.default.fileExists(atPath: server.url.path) }

    func dispatch(_ request: Request) throws -> Reply {
        let result: LabResult = try decode(simulate(server: server.load() ?? "", request: json(request)))
        try server.save(result.server)
        return result.reply
    }
}
