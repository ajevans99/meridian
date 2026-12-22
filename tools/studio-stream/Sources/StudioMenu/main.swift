#if os(macOS)
  import AppKit
  import SwiftUI

  struct Status: Decodable, Sendable {
    let story, controller, device, resources, mode, url: String
  }

  @MainActor
  final class Companion: ObservableObject {
    @Published var status: Status?
    @Published var message = "Starting local service…"
    private let service = Process()
    private let control = Pipe()

    init() {
      NSApplication.shared.setActivationPolicy(.accessory)
      let args = CommandLine.arguments
      guard args.count == 4 else {
        message = "Use the Studio launcher"
        return
      }
      let updates = Pipe()
      service.executableURL = URL(fileURLWithPath: args[1])
      service.arguments = Array(args.dropFirst(2))
      service.standardOutput = updates
      service.standardInput = control
      do { try service.run() } catch {
        message = "Launch failed"
        return
      }
      Task {
        do {
          for try await line in updates.fileHandleForReading.bytes.lines {
            status = try JSONDecoder().decode(Status.self, from: Data(line.utf8))
          }
        } catch { stop() }
        status = nil
        message = "Service exited. Check the launcher for cleanup errors."
      }
    }

    func stop() {
      if service.isRunning {
        try? control.fileHandleForWriting.close()
        message = "Stopping and checking cleanup…"
        status = nil
      } else {
        NSApp.terminate(nil)
      }
    }
  }

  @main
  struct StudioMenu: App {
    @StateObject private var host = Companion()
    var body: some Scene {
      MenuBarExtra("Meridian Studio", systemImage: "iphone.gen3") {
        if let s = host.status {
          Text("Booking Lab · \(s.story)")
          Text(s.mode)
          Text("Controller · \(s.controller)")
          Text(s.device)
          Text(s.resources)
          Divider()
          Button("Pair local browser") {
            if let url = URL(string: s.url) { NSWorkspace.shared.open(url) }
          }
        } else {
          Text(host.message)
        }
        Button(host.status == nil ? "Stop / Quit" : "Stop", role: .destructive) { host.stop() }
      }
    }
  }
#else
  @main enum StudioMenu { static func main() { print("StudioMenu requires macOS") } }
#endif
