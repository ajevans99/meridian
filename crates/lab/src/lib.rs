#[cfg(not(target_arch = "wasm32"))]
uniffi::setup_scaffolding!();

use meridian_core::booking::{
    LabResult, Operation, PURCHASE_ID, RECOVERY_ID, Reply, Request, ResultCode,
};
use meridian_world::connecting::*;
use serde::{Deserialize, Serialize};

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn timeline(hold_s: u32, reply_s: u32) -> Result<String, String> {
    use meridian_world::{Case, Fixture, World};
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/seat-12a/scenario.json"))
            .map_err(|e| e.to_string())?;
    let mut world = World::new(
        fixture.inputs,
        Case {
            id: "lab".into(),
            hold_s: hold_s.into(),
            reply_s: reply_s.into(),
        },
    )
    .map_err(|e| e.to_string())?;
    serde_json::to_string(&world.run_until(Tick(u64::MAX))).map_err(|e| e.to_string())
}

/// Isolated fixture account. Persist this independently of the client snapshot.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    remote: bool,
    decision: Option<ResultCode>,
}

fn purchase(remote: bool) -> ResultCode {
    let mut world = network(1, 1);
    let mut offer = trip(&[1]);
    offer.legs[0].claims.push((Passenger(1), "12A".into()));
    let hold = Input::Reserve(offer, Tick(300));
    let mut bank = Provider::default();
    for id in if remote { vec![2, 1] } else { vec![1] } {
        let mut request = hold.clone();
        if id == 2 {
            let mut other = trip(&[2]);
            other.legs[0].claims.push((Passenger(2), "12A".into()));
            request = Input::Reserve(other, Tick(300));
        }
        if world.apply(event(id, 0, request)).is_err() {
            return ResultCode::Conflict;
        }
        world
            .apply(event(id + 10, 0, Input::Checkout(id)))
            .expect("unexpired reservation");
        for (step, effect) in [(20, Effect::Authorize), (30, Effect::Capture)] {
            let action = ActionId(id, effect);
            let result = bank.execute(Call(action, Outcome::Success(id + step)));
            world
                .apply(event(id + step, 0, Input::Report(action, result)))
                .expect("pending effect");
        }
    }
    match world.bookings()[&1].status.order {
        Some(Order::Confirmed) => ResultCode::Confirmed,
        _ => ResultCode::Declined,
    }
}

fn dispatch(server: &str, request: &str) -> Option<LabResult> {
    let mut server: Server = match server {
        "" => Server::default(),
        "remote" => Server {
            remote: true,
            ..Server::default()
        },
        _ => serde_json::from_str(server).ok()?,
    };
    let req: Request = serde_json::from_str(request).ok()?;
    let expected = if req.operation == Operation::Recover {
        RECOVERY_ID
    } else {
        PURCHASE_ID
    };
    if req.version != 1 || req.id != expected {
        return None;
    }
    let result = match req.operation {
        Operation::Purchase => *server
            .decision
            .get_or_insert_with(|| purchase(server.remote)),
        Operation::Query | Operation::Recover => server.decision.unwrap_or(ResultCode::Missing),
    };
    Some(LabResult {
        server: serde_json::to_string(&server).ok()?,
        reply: Reply {
            version: 1,
            id: req.id,
            result,
        },
    })
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn simulate(server: String, request: String) -> String {
    serde_json::to_string(&dispatch(&server, &request)).unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn experiment_manifest(study: &str) -> Result<String, String> {
    meridian_world::experiment::template(study)
        .map(str::to_owned)
        .map_err(|e| e.to_string())
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn experiment(manifest: &str) -> Result<String, String> {
    let report = meridian_world::experiment::Manifest::parse(manifest)
        .and_then(|m| m.run_local())
        .map_err(|e| e.to_string())?;
    serde_json::to_string(&report).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(server: &str, operation: Operation) -> LabResult {
        let id = if operation == Operation::Recover {
            RECOVERY_ID
        } else {
            PURCHASE_ID
        };
        let request = Request {
            version: 1,
            operation,
            id: id.into(),
        };
        let wire = simulate(server.into(), serde_json::to_string(&request).unwrap());
        serde_json::from_str(&wire).unwrap()
    }
    #[test]
    fn authoritative_order_survives_reply_loss() {
        let before = run("", Operation::Query);
        assert_eq!(before.reply.result, ResultCode::Missing);
        let order = run(&before.server, Operation::Purchase);
        assert_eq!(order.reply.result, ResultCode::Confirmed);
        for op in [Operation::Query, Operation::Recover, Operation::Purchase] {
            let retried = run(&order.server, op);
            assert_eq!(order.server, retried.server);
            assert_eq!(retried.reply.result, ResultCode::Confirmed);
        }
        let other = run("remote", Operation::Purchase);
        assert_eq!(other.reply.result, ResultCode::Conflict);
        assert_eq!(run(&other.server, Operation::Query), other);
    }

    #[test]
    fn unsupported_inputs_never_dispatch() {
        for invalid in [
            r#"{"version":2,"operation":"purchase","id":"9007199254740993"}"#,
            r#"{"version":1,"operation":"purchase","id":"1"}"#,
            r#"{"version":1,"operation":"purchase","id":9007199254740993}"#,
        ] {
            assert_eq!(simulate(String::new(), invalid.into()), "null");
        }
    }
}
