import Foundation
import SQLite3

enum StoreFailure: Error { case open, read, write }

/// A complete Rust snapshot includes navigation, draft and pending intent.
/// One SQLite statement publishes them together. No runtime handle is persisted.
struct SnapshotStore: Sendable {
    let url: URL

    private func withDatabase<T>(_ block: (OpaquePointer) throws -> T) throws -> T {
        var db: OpaquePointer?
        defer { sqlite3_close(db) }
        guard sqlite3_open(url.path, &db) == SQLITE_OK, let db else { throw StoreFailure.open }
        sqlite3_busy_timeout(db, 2000)
        let setup = "PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS snapshot (id INTEGER PRIMARY KEY, body BLOB NOT NULL);"
        guard sqlite3_exec(db, setup, nil, nil, nil) == SQLITE_OK else { throw StoreFailure.open }
        return try block(db)
    }

    func load() throws -> String? {
        try withDatabase { db in
            var stmt: OpaquePointer?
            defer { sqlite3_finalize(stmt) }
            guard sqlite3_prepare_v2(db, "SELECT body FROM snapshot WHERE id=1", -1, &stmt, nil) == SQLITE_OK else {
                throw StoreFailure.read
            }
            switch sqlite3_step(stmt) {
            case SQLITE_DONE: return nil
            case SQLITE_ROW:
                let size = Int(sqlite3_column_bytes(stmt, 0))
                guard size > 0, let bytes = sqlite3_column_blob(stmt, 0),
                      let text = String(data: Data(bytes: bytes, count: size), encoding: .utf8)
                else { throw StoreFailure.read }
                return text
            default: throw StoreFailure.read
            }
        }
    }

    func save(_ text: String) throws {
        try withDatabase { db in
            try Data(text.utf8).withUnsafeBytes { bytes in
                var stmt: OpaquePointer?
                defer { sqlite3_finalize(stmt) }
                let sql = "INSERT OR REPLACE INTO snapshot (id, body) VALUES (1, ?)"
                guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK,
                      sqlite3_bind_blob64(stmt, 1, bytes.baseAddress, UInt64(bytes.count), nil) == SQLITE_OK,
                      sqlite3_step(stmt) == SQLITE_DONE
                else { throw StoreFailure.write }
            }
        }
    }
}
