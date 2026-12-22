import Foundation

/// The helper's stderr is a separate channel from binary stdout.
public enum DisplayEvent: Equatable, Sendable {
    case waiting
    case ready(width: Int, height: Int, encodedWidth: Int, encodedHeight: Int)
    case failed(code: String, retryable: Bool)

    public init(json: Data) throws {
        struct Line: Decodable {
            let `protocol`: Int
            let waiting: String?
            let ready: Bool?
            let width, height, encodedWidth, encodedHeight: Int?
            let error: String?
            let retryable: Bool?
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let line = try decoder.decode(Line.self, from: json)
        guard line.protocol == 3 else { throw CaptureError.unsupportedProtocol }
        switch line.ready {
        case nil where line.waiting == "framebuffer":
            self = .waiting
        case false:
            guard let code = line.error, let retryable = line.retryable else {
                throw CaptureError.invalidHandshake
            }
            self = .failed(code: code, retryable: retryable)
        case true:
            guard let w = line.width, let h = line.height,
                  let ew = line.encodedWidth, let eh = line.encodedHeight,
                  w > 0, h > 0, ew > 0, eh > 0, ew.isMultiple(of: 2), eh.isMultiple(of: 2)
            else { throw CaptureError.invalidHandshake }
            self = .ready(width: w, height: h, encodedWidth: ew, encodedHeight: eh)
        default:
            throw CaptureError.invalidHandshake
        }
    }
}

public enum CaptureError: Error, Equatable {
    case unsupportedProtocol, invalidHandshake, invalidLength, truncatedRecord
}

public struct VideoFrame: Sendable {
    public let ptsMicros: UInt64
    public let keyframe: Bool
    public let annexB: Data

    /// One blocking read loop per helper on a dedicated I/O thread.
    /// A clean EOF occurs only between records. Discard the pipe on error.
    public static func read(from pipe: FileHandle) throws -> Self? {
        try read { try pipe.read(upToCount: $0) }
    }

    static func read(_ chunk: (Int) throws -> Data?) throws -> Self? {
        func exact(_ count: Int) throws -> Data {
            var buffer = Data()
            while buffer.count < count {
                guard let part = try chunk(count - buffer.count), !part.isEmpty else {
                    if buffer.isEmpty { return buffer }
                    throw CaptureError.truncatedRecord
                }
                buffer.append(part)
            }
            return buffer
        }
        let header = try exact(13)
        guard !header.isEmpty else { return nil }
        let count = header.prefix(4).reduce(0) { ($0 << 8) | Int($1) }
        guard (1...8_388_608).contains(count) else { throw CaptureError.invalidLength }
        let pts = header.suffix(8).reduce(UInt64.zero) { ($0 << 8) | UInt64($1) }
        let payload = try exact(count)
        guard !payload.isEmpty else { throw CaptureError.truncatedRecord }
        return Self(ptsMicros: pts, keyframe: header[4] & 1 != 0, annexB: payload)
    }
}

/// Single-slot mailbox between the pipe reader and a slower transport.
/// Serialize calls and drain in order. Never spawn one queued task per frame.
public struct VideoMailbox {
    public enum Command: Equatable {
        case keyframe
        public var stdin: Data { Data("{\"type\":\"keyframe\"}\n".utf8) }
    }

    public private(set) var generation = UUID()
    public private(set) var discarded = 0
    private var pending: VideoFrame?
    private var awaitingKeyframe = true

    public init() {}

    /// Start a new attachment and invalidate callbacks from the previous reader.
    public mutating func reconnect() -> Command {
        generation = UUID()
        if pending != nil { discarded += 1 }
        pending = nil
        awaitingKeyframe = true
        return .keyframe
    }

    public mutating func offer(_ frame: VideoFrame, generation source: UUID) -> Command? {
        guard source == generation else {
            discarded += 1
            return nil
        }
        if frame.keyframe {
            if pending != nil { discarded += 1 }
            pending = frame
            awaitingKeyframe = false
        } else if awaitingKeyframe {
            discarded += 1
        } else if pending != nil {
            // Dropping a reference frame breaks every following delta until the next IDR.
            // Keep the last decodable frame available and coalesce recovery requests.
            discarded += 1
            awaitingKeyframe = true
            return .keyframe
        } else {
            pending = frame
        }
        return nil
    }

    public mutating func take() -> VideoFrame? {
        defer { pending = nil }
        return pending
    }
}
