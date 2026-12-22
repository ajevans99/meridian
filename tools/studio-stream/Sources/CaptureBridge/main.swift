import Foundation
import StudioStream

// Separate blocking readers. The parent owns the helper and forwards only
// keyframe requests from our stderr. stdout is a length-prefixed access unit
// followed by no padding, with the original flags and timestamp.
final class Bridge: @unchecked Sendable {
  private let condition = NSCondition()
  private var mailbox = VideoMailbox()
  private var ready = false
  private var ended = false
  private let messages = NSLock()

  private func emit(_ data: Data) throws {
    messages.lock()
    defer { messages.unlock() }
    try FileHandle.standardError.write(contentsOf: data)
  }

  func display(_ channel: FileHandle) throws {
    var line = Data()
    while true {
      let bytes = channel.availableData
      if bytes.isEmpty { throw CaptureError.truncatedRecord }
      for byte in bytes {
        guard line.count < 4096 else { throw CaptureError.invalidHandshake }
        if byte != 10 {
          line.append(byte)
          continue
        }
        defer { line.removeAll(keepingCapacity: true) }
        guard line.first == 123 else { continue }
        switch try DisplayEvent(json: line) {
        case .waiting: continue
        case .failed: throw CaptureError.invalidHandshake
        case .ready:
          // A geometry change requires a fresh attachment. This
          // also flushes any video buffered in either OS pipe.
          condition.lock()
          guard !ready else {
            condition.unlock()
            throw CaptureError.invalidHandshake
          }
          let request = mailbox.reconnect()
          ready = true
          condition.unlock()
          try emit(line + Data([10]))
          try emit(request.stdin)
        }
      }
    }
  }

  func read() throws {
    while true {
      condition.lock()
      let source = ready ? mailbox.generation : nil
      condition.unlock()
      guard let frame = try VideoFrame.read(from: .standardInput) else { break }
      guard let source else { continue }
      condition.lock()
      let request = mailbox.offer(frame, generation: source)
      condition.signal()
      condition.unlock()
      if let request { try emit(request.stdin) }
    }
    condition.lock()
    ended = true
    condition.signal()
    condition.unlock()
  }

  func drain() throws {
    while true {
      condition.lock()
      var next = mailbox.take()
      while next == nil && !ended {
        condition.wait()
        next = mailbox.take()
      }
      condition.unlock()
      guard let frame = next else { return }
      var size = UInt32(frame.annexB.count).bigEndian
      var pts = frame.ptsMicros.bigEndian
      var header = withUnsafeBytes(of: &size) { Data($0) }
      header.append(frame.keyframe ? 1 : 0)
      withUnsafeBytes(of: &pts) { header.append(contentsOf: $0) }
      try FileHandle.standardOutput.write(contentsOf: header)
      try FileHandle.standardOutput.write(contentsOf: frame.annexB)
    }
  }
}

let bridge = Bridge()
let descriptor = Int32(CommandLine.arguments[1])!
DispatchQueue.global().async {
  do { try bridge.display(FileHandle(fileDescriptor: descriptor)) } catch { exit(2) }
}
DispatchQueue.global().async {
  do { try bridge.read() } catch { exit(3) }
}
try bridge.drain()
