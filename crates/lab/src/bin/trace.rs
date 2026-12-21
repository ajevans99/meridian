//! Reference trace from the same fixture and application transition used by the bindings.
use meridian_core::booking::{LabResult, transition};
use meridian_lab::simulate;
use serde_json::json;
fn main() {
    let mut trace = vec![];
    let mut snapshot = String::new();
    let mut server = String::new();
    for intent in ["select", "buy", "lost", "resume"] {
        let screen = transition(&snapshot, &json!({"version":1,"intent":intent}).to_string());
        snapshot = screen.snapshot.clone();
        trace.push(screen.clone());
        if let Some(request) = screen.effect {
            let response: LabResult =
                serde_json::from_str(&simulate(server, serde_json::to_string(&request).unwrap()))
                    .unwrap();
            server = response.server;
            if intent == "resume" {
                trace.push(transition(
                    &snapshot,
                    &serde_json::to_string(&response.reply).unwrap(),
                ));
            }
        }
    }
    println!("{}", serde_json::to_string(&trace).unwrap());
}
