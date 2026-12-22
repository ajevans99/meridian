import ComposableArchitecture
import SwiftUI
import UIKit

@Reducer
struct BookingFeature {
    @ObservableState
    struct State: Equatable {
        var screen: Screen?
        var busy = false
        var lifecycle: Intent?
        var error = false
    }
    enum Action {
        case send(Intent, loseReply: Bool = false)
        case received(Screen)
        case failed
    }
    let host: SessionHost

    var body: some ReducerOf<Self> {
        Reduce { state, action in
            switch action {
            case let .send(intent, loseReply):
                if state.busy {
                    if intent == .resume || intent == .background { state.lifecycle = intent }
                    return .none
                }
                state.busy = true
                state.error = false
                return .run { [host] send in
                    do {
                        let screen = try await host.send(intent, loseReply: loseReply)
                        await send(.received(screen))
                    } catch {
                        await send(.failed)
                    }
                }
            case let .received(screen):
                state.busy = false
                state.screen = screen
                if let next = state.lifecycle {
                    state.lifecycle = nil
                    return .send(.send(next))
                }
                return .none
            case .failed:
                state.busy = false
                state.lifecycle = nil
                state.error = true
                return .none
            }
        }
    }
}

struct BookingCard: View {
    let stage: Stage
    let draft: String
    let send: (Intent, Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("MERIDIAN   /   BOOKING LAB").font(.caption.bold()).tracking(2)
            Text("DTW → SEA").font(.largeTitle.bold()).accessibilityLabel("Detroit to Seattle")
            Label(draft.isEmpty ? "Window seat available to inspect" : "Seat \(draft)",
                  systemImage: "airplane")
            Divider()
            Text(stage.summary).font(.title2.weight(.semibold)).accessibilityAddTraits(.isHeader)
            if let primary = stage.primary {
                Button(primary.title) { send(primary.intent, false) }
                    .buttonStyle(.borderedProminent).controlSize(.large)
            }
            if stage == .selected {
                Button("Book and simulate a lost reply") { send(.buy, true) }
            }
            if stage != .reauthenticate && stage != .unsupported {
                Button("Simulate local data loss") { send(.localLoss, false) }
            }
            Text("Development simulation · No real charges").font(.footnote).foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(24)
        .background(.background, in: RoundedRectangle(cornerRadius: 24))
    }
}

struct BookingView: View {
    let store: StoreOf<BookingFeature>
    @Environment(\.scenePhase) var phase
    let arguments = ProcessInfo.processInfo.arguments

    var body: some View {
        ScrollView {
            if store.error {
                Text("Couldn’t read or save your booking.")
                Button("Retry recovery") { store.send(.send(.resume)) }
            } else if let screen = store.screen {
                BookingCard(stage: screen.stage, draft: screen.draft) {
                    store.send(.send($0, loseReply: $1))
                }
                .disabled(store.busy)
                .padding()
            } else {
                ProgressView("Opening saved session…")
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .onChange(of: phase) { _, new in
            if new == .background { store.send(.send(.background)) }
            if new == .active && store.screen != nil { store.send(.send(.resume)) }
        }
        .onChange(of: store.screen?.stage) { _, stage in
            guard let stage else { return }
            UIAccessibility.post(notification: .announcement, argument: stage.summary)
            if arguments.contains("--record") {
                let path = URL.documentsDirectory.appendingPathComponent("lab-stage.txt")
                try? stage.rawValue.write(to: path, atomically: true, encoding: .utf8)
            }
        }
        .task {
            await store.send(.send(.resume)).finish()
            #if targetEnvironment(simulator) && DEBUG
            // Local Studio launches only. A fresh nonce distinguishes a
            // settled restore from a marker left by an earlier process.
            if let index = arguments.firstIndex(of: "--studio"),
               let id = arguments.dropFirst(index + 1).first.flatMap(UUID.init(uuidString:)) {
                if arguments.contains("--studio-select") {
                    await store.send(.send(.select)).finish()
                }
                if arguments.contains("--studio-lost"), store.screen?.stage == .selected {
                    await store.send(.send(.buy, loseReply: true)).finish()
                }
                if let stage = store.screen?.stage, !store.error {
                    let marker = URL.documentsDirectory.appendingPathComponent("studio-ready")
                    try? "\(id.uuidString) \(stage.rawValue)".write(
                        to: marker, atomically: true, encoding: .utf8)
                }
            }
            #endif
            if arguments.contains("--lose-reply") {
                try? await Task.sleep(for: .seconds(1))
                await store.send(.send(.select)).finish()
                try? await Task.sleep(for: .seconds(1))
                await store.send(.send(.buy, loseReply: true)).finish()
            }
        }
    }
}

@main
struct BookingLabApp: App {
    let store: StoreOf<BookingFeature>
    init() {
        let files = URL.applicationSupportDirectory
        try? FileManager.default.createDirectory(at: files, withIntermediateDirectories: true)
        let host = SessionHost(
            store: SnapshotStore(url: files.appendingPathComponent("session.sqlite")),
            transport: WorldTransport(server: SnapshotStore(url: files.appendingPathComponent("world.sqlite")))
        )
        store = Store(initialState: BookingFeature.State()) { BookingFeature(host: host) }
    }
    var body: some Scene {
        WindowGroup {
            #if DEBUG && targetEnvironment(simulator)
            if let id = ProcessInfo.processInfo.environment["MERIDIAN_STUDIO"],
               id.count == 32, id.allSatisfy({ $0.isHexDigit }) {
                StudioView(session: id)
            } else {
                BookingView(store: store)
            }
            #else
            BookingView(store: store)
            #endif
        }
    }
}

#if DEBUG
#Preview("Studio booking stories") {
    ScrollView {
        ForEach(studioStories.indices, id: \.self) { index in
            let (stage, story) = studioStories[index]
            Text(story.hasPrefix("preview.") ? "Visual override · " + story : story)
            BookingCard(stage: stage, draft: story.hasPrefix("preview.") ? "" : "12A", send: { _, _ in })
                .disabled(true)
        }
    }
}
#endif
