//! Offline controller for the synthetic Booking Lab. No connected transport.
use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum StudioAction {
    Select,
    Buy,
    Lose,
    Restore,
    Deliver,
    Rewind,
}

#[derive(Serialize)]
pub struct StudioMessage {
    pub version: u8,
    pub session: String,
    pub generation: u32,
    pub sequence: u32,
    action: StudioAction,
}

// Each row is a barrier. Sequence is session-wide, including across restoration.
const STORY: &[(u32, StudioAction)] = &[
    (1, StudioAction::Select),
    (1, StudioAction::Buy),
    (1, StudioAction::Lose),
    (2, StudioAction::Restore),
    (2, StudioAction::Deliver),
    (3, StudioAction::Rewind),
    (3, StudioAction::Buy),
    (3, StudioAction::Deliver),
];

fn main() {
    let session = std::env::args().nth(1).expect("synthetic session id");
    assert!(session.len() == 32 && session.bytes().all(|b| b.is_ascii_hexdigit()));
    for (i, &(generation, action)) in STORY.iter().enumerate() {
        let message = StudioMessage {
            version: 1,
            session: session.clone(),
            generation,
            sequence: u32::try_from(i + 1).unwrap(),
            action,
        };
        println!("{}", serde_json::to_string(&message).unwrap());
    }
}
