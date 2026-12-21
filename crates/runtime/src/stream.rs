//! Server-only availability stream. Authenticate and set frame limits on upgrade.
use crate::feed::Feed;
use axum::extract::ws::{Message, WebSocket};
use prost::Message as ProtoMessage;
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval, timeout};

// Wire tags match contracts/availability.proto. Keep protoc out of normal builds.
#[derive(Clone, PartialEq, ProtoMessage)]
struct Availability {
    #[prost(uint32, tag = "1")]
    version: u32,
    #[prost(string, tag = "2")]
    key: String,
    #[prost(uint64, tag = "3")]
    epoch: u64,
    #[prost(uint64, tag = "4")]
    base: u64,
    #[prost(uint64, tag = "5")]
    revision: u64,
    #[prost(bytes = "vec", tag = "6")]
    payload: Vec<u8>,
}

impl Availability {
    fn next(feed: &Feed, key: &str, epoch: Option<u64>, after: Option<u64>) -> Option<Self> {
        let view = feed.read(key, epoch, after);
        let base = if view["kind"] == "delta" { after? } else { 0 };
        Some(Self {
            version: 2,
            key: key.to_owned(),
            epoch: view["epoch"].as_u64()?,
            base,
            revision: view["revision"].as_u64()?,
            payload: serde_json::to_vec(&view).ok()?,
        })
    }
}

pub async fn serve(
    mut socket: WebSocket,
    feed: Feed,
    key: String,
    mut epoch: Option<u64>,
    mut after: Option<u64>,
) {
    let mut poll = interval(Duration::from_millis(100));
    poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut first = true;
    loop {
        tokio::select! {
            msg = socket.recv() => match msg {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                // Clients reconnect to change cursor or resource. No commands here.
                _ => return,
            },
            _ = poll.tick() => {}
        }
        if !first && feed.revision(&key) == after {
            continue;
        }
        let Some(frame) = Availability::next(&feed, &key, epoch, after) else {
            return;
        };
        // No private backlog. Bound one blocked write, then force reconnect.
        let send = socket.send(Message::Binary(frame.encode_to_vec().into()));
        if !matches!(timeout(Duration::from_secs(2), send).await, Ok(Ok(()))) {
            return;
        }
        first = false;
        epoch = Some(frame.epoch);
        after = Some(frame.revision);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn protobuf_follows_snapshot_delta_and_epoch_reset() {
        let feed = Feed::new(u64::MAX);
        let key = "DTW-SEA";
        feed.publish(key, vec!["12A".into()], 10);
        feed.publish(key, vec![], 15);
        for (epoch, after, expected_base, kind) in [
            (None, None, 0, "snapshot"),
            (Some(u64::MAX), Some(10), 10, "delta"),
            (Some(u64::MAX), Some(15), 15, "delta"),
            (Some(1), Some(10), 0, "snapshot"),
        ] {
            let bytes = Availability::next(&feed, key, epoch, after)
                .unwrap()
                .encode_to_vec();
            let msg = Availability::decode(&bytes[..]).unwrap();
            assert_eq!(msg.version, 2);
            assert_eq!(msg.base, expected_base);
            assert_eq!(msg.revision, 15);
            assert_eq!(msg.epoch, u64::MAX);
            let view: Value = serde_json::from_slice(&msg.payload).unwrap();
            assert_eq!(view["kind"], kind);
            assert_eq!(view, feed.read(key, epoch, after));
        }
    }
}
