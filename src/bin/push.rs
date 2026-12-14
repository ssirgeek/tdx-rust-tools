//! eltdx-rust-push: subscribe to codes via the eltdx Rust SDK and emit
//! one JSON object per line on stdout for every push event.
//! Line shapes:
//!   {"type":"snapshot","code":"SH600000","last":10.72,"open":10.76,
//!    "high":10.89,"low":10.68,"preclose":10.86,"amount":705135680.0,
//!    "volume_lots":655270.0}
//!   {"type":"gap"}  (server gap: the reader should resync)
//! The reader (the Python monitor daemon) applies snapshot lines the same
//! way it applies poll_push records. The process runs until killed.
//! Usage: eltdx-rust-push SH600000 SZ000001 ...
use eltdx::{
    BatchItemState, OperationOptions, PushEvent, SecurityId, SubscriptionOptions, TdxClient,
};
use serde_json::{json, Value};
use std::io::Write;
use std::time::Duration;

// Known-good 7709 hosts (from the Python eltdx default list), tried in order.
const HOSTS: [&str; 3] = [
    "116.205.183.150:7709",
    "116.205.171.132:7709",
    "111.230.186.52:7709",
];

fn snap_json(s: &eltdx::Snapshot) -> Value {
    let change_pct = s.change_pct().map(|r| match r.unit() {
        eltdx::RatioUnit::Fraction => r.value().as_f64() * 100.0,
        _ => r.value().as_f64(),
    });
    json!({
        "type": "snapshot",
        "code": s.id().to_string().to_uppercase(),
        "last": s.last().as_f64(),
        "open": s.open().as_f64(),
        "high": s.high().as_f64(),
        "low": s.low().as_f64(),
        "preclose": s.pre_close().as_f64(),
        "amount": s.amount().value().as_f64(),
        "volume_lots": s.total().value().as_f64(),
        "change_pct": change_pct,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", "Usage: push SH600000 SZ000001 ...\n\nSubscribe to realtime updates and emit one JSON object per line\n(snapshot / gap) until killed.");
        return Ok(());
    }
    if args.is_empty() {
        return Ok(());
    }
    let mut codes: Vec<String> = args.iter().map(|c| c.to_uppercase()).collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes
        .iter()
        .filter_map(|c| c.parse().ok())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    // Retry the whole host list a few times before giving up: at the
    // 09:00 open the TDX hosts can all time out ("operation deadline
    // elapsed", 2026-11-20) and exiting then leaves the daemon on Python
    // for the whole session. 3 rounds x 3 hosts x 30s timeout + 10s
    // sleeps ~= 5 min max; after that exit 0 so the daemon falls back
    // to Python instead of holding a dead bridge.
    const MAX_ROUNDS: u32 = 3;
    let mut last_err: Option<Box<dyn std::error::Error>> = None;
    for round in 1..=MAX_ROUNDS {
        for host in HOSTS {
            let endpoint: std::net::SocketAddr = match host.parse() {
                Ok(e) => e,
                Err(_) => continue,
            };
            match run_bridge(endpoint, &ids) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    eprintln!("eltdx-rust-push: host {host} failed: {e}");
                    last_err = Some(e);
                    continue;
                }
            }
        }
        if round < MAX_ROUNDS {
            eprintln!(
                "eltdx-rust-push: all hosts failed (round {round}/{MAX_ROUNDS}), retrying in 10s"
            );
            std::thread::sleep(Duration::from_secs(10));
        }
    }
    if let Some(e) = last_err {
        eprintln!("eltdx-rust-push: all hosts failed after {MAX_ROUNDS} rounds: {e}");
    }
    Ok(())
}

fn run_bridge(
    endpoint: std::net::SocketAddr,
    ids: &[SecurityId],
) -> Result<(), Box<dyn std::error::Error>> {
    let client = TdxClient::builder()
        .endpoints(vec![endpoint])
        .pool_size(1)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(30))
        .build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(30));
    let sub_opts = SubscriptionOptions::default();
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut sub = client.quotes().subscribe(ids, &sub_opts, &options)?;
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        loop {
            match sub.next_event(&options)? {
                Some(PushEvent::Initial(batch)) | Some(PushEvent::Resynchronized(batch)) => {
                    for item in batch.items() {
                        if let BatchItemState::Present(s) = item.state() {
                            writeln!(out, "{}", serde_json::to_string(&snap_json(s))?)?;
                        }
                    }
                    out.flush()?;
                }
                Some(PushEvent::Update(u)) => {
                    let s = u.snapshot();
                    writeln!(out, "{}", serde_json::to_string(&snap_json(s))?)?;
                    out.flush()?;
                }
                Some(PushEvent::Gap(_)) => {
                    writeln!(out, "{{\"type\":\"gap\"}}")?;
                    out.flush()?;
                }
                Some(_) => {
                    // Future event kinds: ignore.
                }
                None => {
                    // No event within the timeout: keep waiting.
                    continue;
                }
            }
        }
    })();
    let cleanup = client.close();
    match (result, cleanup) {
        (Err(e), Err(c)) => {
            eprintln!("close also failed: {c}");
            Err(e.into())
        }
        (Err(e), _) => Err(e.into()),
        (Ok(()), Err(c)) => Err(c.into()),
        (Ok(()), Ok(())) => Ok(()),
    }
}
