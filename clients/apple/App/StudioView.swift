#if DEBUG && targetEnvironment(simulator)
import ComposableArchitecture
import SwiftUI

// Isolated from app lifecycle intents. Only the driver owns the story cursor.
@Reducer
struct StudioFeature {
    @ObservableState
    struct State: Equatable {
        var pending: StudioMessage?
        var frame: StudioFrame?
        var failed = false
    }
    enum Action {
        case inspect(StudioMessage)
        case received(StudioFrame)
        case failed(StudioMessage)
    }
    let studio: Studio

    var body: some ReducerOf<Self> {
        Reduce { state, action in
            switch action {
            case let .inspect(message):
                guard state.pending == nil, !state.failed else { return .none }
                state.pending = message
                return .run { [studio] send in
                    do {
                        let result = try await studio.step(message)
                        await send(.received(result))
                    } catch {
                        await send(.failed(message))
                    }
                }
            case let .received(frame):
                guard state.pending == frame.message else { return .none }
                state.pending = nil
                state.frame = frame
                return .none
            case let .failed(message):
                guard state.pending == message else { return .none }
                state.pending = nil
                state.failed = true
                return .none
            }
        }
    }
}

struct StudioView: View {
    let directory: URL
    @State private var store: StoreOf<StudioFeature>

    init(session: String) {
        let path = URL.documentsDirectory.appendingPathComponent("studio-" + session)
        directory = path
        let studio = Studio(directory: path, session: session)
        _store = State(initialValue: Store(initialState: StudioFeature.State()) {
            StudioFeature(studio: studio)
        })
    }

    private func card(_ frame: StudioFrame) -> some View {
        BookingCard(stage: frame.screen.stage, draft: frame.screen.draft, send: { _, _ in })
            .disabled(true)
            .frame(width: 360)
            .fixedSize(horizontal: false, vertical: true)
    }

    var body: some View {
        VStack {
            if let frame = store.frame {
                ScrollView { card(frame) }
            } else {
                ProgressView("Waiting for Studio")
            }
        }
        .task {
            // The driver publishes one atomic file at a time inside this app's sandbox.
            let inbox = directory.appendingPathComponent("input.json")
            do {
                while !Task.isCancelled {
                    try await Task.sleep(for: .milliseconds(100))
                    guard FileManager.default.fileExists(atPath: inbox.path) else { continue }
                    let message = try JSONDecoder().decode(StudioMessage.self, from: Data(contentsOf: inbox))
                    try FileManager.default.removeItem(at: inbox)
                    await store.send(.inspect(message)).finish()
                    guard !store.failed, let frame = store.frame, frame.message == message,
                          let png = ImageRenderer(content: card(frame)).uiImage?.pngData()
                    else { throw StoreFailure.read }
                    let output = directory.appendingPathComponent(String(message.sequence))
                    try png.write(to: output.appendingPathExtension("png"), options: .atomic)
                    try JSONEncoder().encode(frame).write(to: output.appendingPathExtension("json"), options: .atomic)
                }
            } catch is CancellationError {
                return
            } catch {
                try? Data().write(to: directory.appendingPathComponent("failed"))
            }
        }
    }
}
#endif
