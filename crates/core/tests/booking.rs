use meridian_core::booking::{Intent, Operation, PURCHASE_ID, Screen, Stage, transition};
use serde_json::{Value, json};
fn user(snapshot: &str, intent: Intent) -> Screen {
    transition(snapshot, &json!({"version":1,"intent":intent}).to_string())
}
fn reply(s: &Screen, result: &str) -> Screen {
    transition(
        &s.snapshot,
        &json!({"version":1,"id":PURCHASE_ID,"result":result}).to_string(),
    )
}
fn buy() -> Screen {
    user(&user("", Intent::Select).snapshot, Intent::Buy)
}
#[test]
fn migrate_and_fail_closed() {
    let old = user(r#"{"version":1,"seat":"12A"}"#, Intent::Resume);
    assert_eq!(old.stage, Stage::Selected);
    assert_eq!(
        serde_json::from_str::<Value>(&old.snapshot).unwrap()["version"],
        2
    );
    for bad in [
        r#"{"version":1,"seat":"12B"}"#,
        r#"{"version":3}"#,
        r#"{"version":2,"stage":"unsafe"}"#,
        "not json",
    ] {
        let screen = user(bad, Intent::Resume);
        assert_eq!((screen.stage, screen.effect), (Stage::Unsupported, None));
    }
    for input in [
        r#"{"version":2,"intent":"buy"}"#,
        r#"{"version":1,"intent":"buy","extra":true}"#,
        r#"{"version":1,"id":9007199254740993,"result":"confirmed"}"#,
        r#"{"version":1,"id":"18446744073709551616","result":"confirmed"}"#,
        r#"{"version":1,"id":"1","result":"verificationRequired"}"#,
    ] {
        let screen = transition(&buy().snapshot, input);
        assert_eq!((screen.stage, screen.effect), (Stage::Unsupported, None));
    }
}
#[test]
fn before_dispatch_and_after_confirmation() {
    let pending = buy();
    let id = pending.effect.as_ref().unwrap().id.clone();
    assert!(id.parse::<u64>().unwrap() > 1 << 53);
    let query = user(&pending.snapshot, Intent::Resume);
    assert_eq!(query.effect.as_ref().unwrap().operation, Operation::Query);
    let retry = reply(&query, "missing");
    assert_eq!(retry.effect, pending.effect);
    let confirmed = reply(&retry, "confirmed");
    assert_eq!(confirmed.stage, Stage::Confirmed);
    assert_eq!(reply(&confirmed, "conflict").stage, Stage::Confirmed);
    let contradiction = reply(&user(&confirmed.snapshot, Intent::Resume), "missing");
    assert_eq!(
        (contradiction.stage, contradiction.effect),
        (Stage::Unknown, None)
    );
    let mut malformed: Value = serde_json::from_str(&pending.snapshot).unwrap();
    malformed["ledger"]["id"] = json!("1");
    assert_eq!(
        user(&malformed.to_string(), Intent::Resume).stage,
        Stage::Unsupported
    );
}
#[test]
fn every_named_stage_handles_all_intents() {
    use Intent::*;
    let pending = buy();
    let cases = [
        user("", Resume),
        user("", Select),
        pending.clone(),
        user(&pending.snapshot, Lost),
        reply(&pending, "confirmed"),
        user("", Offline),
        reply(&pending, "expired"),
        reply(&pending, "declined"),
        reply(&pending, "stale"),
        reply(&pending, "conflict"),
        user("unsafe", Resume),
        user("", LocalLoss),
    ];
    let manifest: Value =
        serde_json::from_str(include_str!("../../../fixtures/client/manifest.json")).unwrap();
    let stages = manifest["enums"]["Stage"].as_array().unwrap();
    assert_eq!(stages.len(), cases.len());
    for (screen, stage) in cases.iter().zip(stages) {
        assert_eq!(json!(screen.stage), *stage);
        for intent in manifest["enums"]["Intent"].as_array().unwrap() {
            let action: Intent = serde_json::from_value(intent.clone()).unwrap();
            let next = user(&screen.snapshot, action);
            let op = next.effect.map(|r| r.operation);
            let expected = match (screen.stage, action) {
                (Stage::Selected, Buy) => Some(Operation::Purchase),
                (Stage::Pending | Stage::Unknown | Stage::Confirmed, Resume) => {
                    Some(Operation::Query)
                }
                (Stage::Reauthenticate, SignIn) => Some(Operation::Recover),
                _ => None,
            };
            assert_eq!(op, expected, "{stage} {intent}");
            if action == Background {
                assert_eq!(next.stage, screen.stage)
            }
            if action == LocalLoss {
                assert_eq!(next.stage, Stage::Reauthenticate)
            }
        }
    }
}
