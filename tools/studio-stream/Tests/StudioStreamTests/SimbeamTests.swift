import Foundation
import XCTest
@testable import StudioStream

final class SimbeamTests: XCTestCase {
    private func event(_ string: String) throws -> DisplayEvent {
        try DisplayEvent(json: Data(string.utf8))
    }

    func testColdBootAndGeometryUpdate() throws {
        XCTAssertEqual(try event(#"{"protocol":3,"waiting":"framebuffer"}"#), .waiting)
        XCTAssertEqual(try event(#"{"ready":true,"protocol":3,"width":400,"height":800,"scale":3,"encoded_width":1200,"encoded_height":2400}"#),
                       .ready(width: 400, height: 800, encodedWidth: 1200, encodedHeight: 2400))
        XCTAssertEqual(try event(#"{"protocol":3,"ready":false,"error":"display_not_ready","retryable":true}"#),
                       .failed(code: "display_not_ready", retryable: true))
        XCTAssertThrowsError(try event(#"{"protocol":2,"waiting":"framebuffer"}"#)) {
            XCTAssertEqual($0 as? CaptureError, .unsupportedProtocol)
        }
        XCTAssertThrowsError(try event(#"{"ready":true,"protocol":3}"#))
    }

    // Handwritten framing fixture. The payload is a marker, not a decodable clip.
    private let record = Data([0,0,0,5, 1, 1,2,3,4,5,6,7,8, 0,0,0,1,0x65])

    func testFragmentedRecords() throws {
        var bytes = record + record
        func readByte(_ count: Int) -> Data? {
            guard !bytes.isEmpty else { return nil }
            return Data([bytes.removeFirst()])
        }
        for _ in 0..<2 {
            let frame = try XCTUnwrap(VideoFrame.read(readByte))
            XCTAssertEqual(frame.ptsMicros, 0x0102030405060708)
            XCTAssertTrue(frame.keyframe)
            XCTAssertEqual(frame.annexB, record.suffix(5))
        }
        XCTAssertNil(try VideoFrame.read(readByte))
    }

    func testMalformedPipeRecords() throws {
        func check(_ data: Data, _ expected: CaptureError) throws {
            let pipe = Pipe()
            try pipe.fileHandleForWriting.write(contentsOf: data)
            try pipe.fileHandleForWriting.close()
            XCTAssertThrowsError(try VideoFrame.read(from: pipe.fileHandleForReading)) {
                XCTAssertEqual($0 as? CaptureError, expected)
            }
        }
        for length in 1..<record.count {
            try check(record.prefix(length), .truncatedRecord)
        }
        try check(Data(repeating: 0, count: 13), .invalidLength)
        try check(Data(repeating: 255, count: 13), .invalidLength)
    }

    func testOverloadAndReconnection() {
        var sink = VideoMailbox()
        let id = sink.generation
        let key = VideoFrame(ptsMicros: 1, keyframe: true, annexB: Data())
        let delta = VideoFrame(ptsMicros: 2, keyframe: false, annexB: Data())
        XCTAssertNil(sink.offer(delta, generation: id))
        XCTAssertNil(sink.take())
        XCTAssertNil(sink.offer(key, generation: id))
        XCTAssertEqual(sink.offer(delta, generation: id)?.stdin, Data("{\"type\":\"keyframe\"}\n".utf8))
        XCTAssertEqual(sink.take()?.ptsMicros, 1)
        XCTAssertNil(sink.offer(delta, generation: id))
        XCTAssertNil(sink.take())
        XCTAssertEqual(sink.discarded, 3)
        XCTAssertNil(sink.offer(key, generation: id))
        XCTAssertTrue(sink.take()?.keyframe == true)
        XCTAssertNil(sink.offer(delta, generation: id))
        XCTAssertEqual(sink.take()?.ptsMicros, 2)
        XCTAssertNil(sink.offer(key, generation: id))
        XCTAssertEqual(sink.reconnect(), .keyframe)
        XCTAssertNil(sink.offer(key, generation: id))
        XCTAssertNil(sink.take())
        XCTAssertNil(sink.offer(key, generation: sink.generation))
        XCTAssertEqual(sink.take()?.ptsMicros, 1)
    }
}
