//! Connected loopback development host. No World or live provider adapter.
use meridian_runtime::feed;
mod owner;
mod protocol;
use meridian_runtime::store;
mod stream;
mod telemetry;
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State, ws::WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::Parser;
use owner::{Message, Request};
use protocol::*;
use serde::Deserialize;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use telemetry::Telemetry;
use tokio::sync::{Semaphore, mpsc, oneshot};

#[derive(Parser, Clone)]
struct Args {
    #[arg(long)]
    data: PathBuf,
    #[arg(long, default_value_t = 8080)]
    port: u16,
    #[arg(long, default_value_t = 64)]
    capacity: usize,
    #[arg(long)]
    traces: Option<PathBuf>,
    #[arg(long)]
    world: Option<PathBuf>,
    /// Local test fault after syncing the named step.
    #[arg(long,value_parser=["checkout","reserve","release","provider"])]
    crash_after: Option<String>,
    #[arg(long)]
    duplicate_callbacks: bool,
    #[arg(long, default_value_t = 0)]
    test_advance_ms: u64,
    #[arg(long, default_value_t = 0)]
    test_delay_ms: u64,
}
#[derive(Clone)]
struct App {
    tx: mpsc::Sender<Message>,
    feed: feed::Feed,
    tele: Telemetry,
    sequence: Arc<AtomicU64>,
    streams: Arc<Semaphore>,
    ingress: Arc<Semaphore>,
}
fn respond((code, value): Reply) -> Response {
    (StatusCode::from_u16(code).unwrap(), Json(value)).into_response()
}
fn auth(h: &HeaderMap) -> Result<u32, StatusCode> {
    match h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        Some("Bearer demo-a") => Ok(1),
        Some("Bearer demo-b") => Ok(2),
        Some("Bearer demo-ops") => Ok(3),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}
fn customer(h: &HeaderMap) -> Result<u32, StatusCode> {
    match auth(h)? {
        3 => Err(StatusCode::FORBIDDEN),
        n => Ok(n),
    }
}
fn access(h: &HeaderMap, key: &str) -> Result<(), StatusCode> {
    if customer(h)? == 2 && key != "DTW-SEA" {
        return Err(StatusCode::FORBIDDEN);
    }
    if !KEYS.contains(&key) {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(())
}
impl App {
    async fn ask(&self, caller: u32, request: Request, headers: &HeaderMap) -> Response {
        let trace = self.sequence.fetch_add(1, Ordering::Relaxed);
        let start = Instant::now();
        // A bounded timing measured by the client, never a business input.
        if let Some(us) = headers
            .get("x-meridian-prepare-us")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n <= 30_000_000)
        {
            self.tele.span(trace, "client", Duration::from_micros(us));
        }
        let (sender, rx) = oneshot::channel();
        if self
            .tx
            .try_send(Message {
                caller,
                trace,
                queued: Instant::now(),
                request,
                reply: Some(sender),
            })
            .is_err()
        {
            self.tele.span(trace, "overload", start.elapsed());
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, "1")],
                Json(error(503, "overloaded").1),
            )
                .into_response();
        }
        self.tele.span(trace, "admission", start.elapsed());
        let reply = match tokio::time::timeout(Duration::from_secs(2), rx).await {
            Ok(Ok(v)) => v,
            _ => {
                self.tele.span(trace, "unknown", start.elapsed());
                busy()
            }
        };
        self.tele.span(trace, "transport", start.elapsed());
        respond(reply)
    }
}
// Reserve a slot before extracting a JSON body. Streaming connections have
// their own lifetime permits after the upgrade. Slow uploads cannot pin every
// writer slot or make readiness depend on a body arriving.
async fn admit(
    State(app): State<App>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Ok(_permit) = app.ingress.try_acquire() else {
        app.tele.span(0, "overload", Duration::ZERO);
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "1")],
            Json(error(503, "overloaded").1),
        )
            .into_response();
    };
    match tokio::time::timeout(Duration::from_secs(5), next.run(req)).await {
        Ok(mut reply) => {
            reply.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            reply
        }
        Err(_) => {
            app.tele.span(0, "unknown", Duration::from_secs(5));
            respond(busy())
        }
    }
}
async fn submit(
    State(app): State<App>,
    h: HeaderMap,
    body: Result<Json<Command>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, StatusCode> {
    let caller = customer(&h)?;
    let Json(cmd) = body.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !cmd.valid()
        || h.get("idempotency-key")
            .is_some_and(|v| v.as_bytes() != cmd.id().as_bytes())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Command::Reserve { key, .. } = &cmd {
        access(&h, key)?
    }
    Ok(app.ask(caller, Request::Submit(cmd), &h).await)
}
async fn lookup(
    State(app): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, StatusCode> {
    if !valid_id(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(app.ask(customer(&h)?, Request::Lookup(id), &h).await)
}
async fn booking(
    State(app): State<App>,
    h: HeaderMap,
    Path(id): Path<u64>,
) -> Result<Response, StatusCode> {
    Ok(app.ask(customer(&h)?, Request::Booking(id), &h).await)
}
#[derive(Deserialize)]
struct Cursor {
    epoch: Option<u64>,
    after: Option<u64>,
}
async fn read(
    State(app): State<App>,
    h: HeaderMap,
    Path(key): Path<String>,
    Query(c): Query<Cursor>,
) -> Result<Json<Value>, StatusCode> {
    access(&h, &key)?;
    Ok(Json(app.feed.read(&key, c.epoch, c.after)))
}
async fn live(
    State(app): State<App>,
    h: HeaderMap,
    Path(key): Path<String>,
    Query(c): Query<Cursor>,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    access(&h, &key)?;
    let permit = app
        .streams
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(ws
        .max_message_size(1024)
        .max_frame_size(1024)
        .write_buffer_size(0)
        .max_write_buffer_size(65536)
        .on_upgrade(move |sock| async move {
            let _guard = permit;
            stream::serve(sock, app.feed, key, c.epoch, c.after).await
        }))
}
async fn metrics(State(app): State<App>, h: HeaderMap) -> Result<Response, StatusCode> {
    if auth(&h)? != 3 {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok((
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        app.tele.metrics(),
    )
        .into_response())
}
#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    let args = Args::parse();
    ensure!(
        (1..=4096).contains(&args.capacity)
            && args.test_advance_ms < 315360000000
            && args.test_delay_ms <= 5000,
        "invalid limits"
    );
    let listener =
        tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, args.port)).await?;
    let tele = Telemetry::new(args.traces.clone());
    if let Some(path) = &args.world {
        let evidence: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        for (name, metric) in [
            ("world_events", "events"),
            ("world_peak_rss_bytes", "peak_rss_bytes"),
            ("world_wall_ms", "wall_ms"),
        ] {
            tele.gauge(
                name,
                evidence["measurements"]["annual"][metric]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("missing annual measurement"))?,
            );
        }
    }
    let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as u64;
    let feed = feed::Feed::new(epoch);
    let tx = owner::start(args, feed.clone(), tele.clone())?;
    let state = App {
        tx: tx.clone(),
        feed,
        tele,
        sequence: Arc::new(AtomicU64::new(epoch)),
        streams: Arc::new(Semaphore::new(64)),
        ingress: Arc::new(Semaphore::new(128)),
    };
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(Duration::from_millis(200));
        loop {
            clock.tick().await;
            let _ = tx.try_send(Message::internal(0, Request::Wake));
        }
    });
    let app = Router::new()
        .route("/v2/commands", post(submit))
        .route("/v2/commands/{id}", get(lookup))
        .route("/v2/bookings/{id}", get(booking))
        .route("/v2/feed/{key}", get(read))
        .route("/v2/stream/{key}", get(live))
        .route("/metrics", get(metrics))
        .layer(DefaultBodyLimit::max(4096))
        .layer(axum::middleware::from_fn_with_state(state.clone(), admit))
        .with_state(state);
    println!("ready {}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}
