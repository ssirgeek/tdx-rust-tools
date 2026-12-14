//! eltdx-rust-snap: fetch last price + change% for codes via the eltdx
//! Rust SDK and print JSON {CODE: [price, changePct]} on stdout.
//! Drop-in for render_renqi.py's fetch_prices (eltdx get_snapshots,
//! on_missing="skip"): price = last, changePct = (last/pre_close - 1)*100.
//! Codes with last==0 or pre_close==0 are skipped (render blank).
//! Usage: eltdx-rust-snap SH600000 SZ000001 ...
use eltdx::{BatchItemState, MissingPolicy, OperationOptions, SecurityId, TdxClient};
use serde_json::{json, Map, Value};
use std::time::Duration;

// Known-good 7709 hosts (from the Python eltdx default list), tried in order.
const HOSTS: [&str; 3] = [
    "116.205.183.150:7709",
    "116.205.171.132:7709",
    "111.230.186.52:7709",
];

fn err_security(e: &eltdx::Error) -> Option<String> {
    // Walk the error and its sources looking for the ("security", CODE)
    // context that require_precision attaches when a code has no price
    // precision (no data at all, e.g. SH920309).
    let mut cur: Option<&(dyn std::error::Error + 'static)> =
        Some(e as &(dyn std::error::Error + 'static));
    while let Some(err) = cur {
        if let Some(el) = err.downcast_ref::<eltdx::Error>() {
            for (k, v) in el.context() {
                if k == "security" {
                    return Some(v.clone());
                }
            }
        }
        cur = err.source();
    }
    None
}

fn fetch_for_host(
    endpoint: std::net::SocketAddr,
    ids: &[SecurityId],
) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    let client = TdxClient::builder()
        .endpoints(vec![endpoint])
        .pool_size(1)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(30))
        .build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(30));
    let result = (|| -> eltdx::Result<Map<String, Value>> {
        let mut out: Map<String, Value> = Map::new();
        // Batch in chunks of 500, like the Python caller. A code with no
        // data at all fails the whole chunk's precision check, so drop
        // the offending code (named in the error context) and retry.
        let mut remaining: Vec<SecurityId> = ids.to_vec();
        for _ in 0..5 {
            if remaining.is_empty() {
                break;
            }
            let mut ok = true;
            for chunk in remaining.chunks(500) {
                match client
                    .quotes()
                    .snapshots_with_policy(chunk, MissingPolicy::AllowPartial, &options)
                {
                    Ok(snaps) => {
                        for item in snaps.items() {
                            if let BatchItemState::Present(s) = item.state() {
                                let last = s.last().as_f64();
                                let pre = s.pre_close().as_f64();
                                if last == 0.0 || pre == 0.0 {
                                    continue;
                                }
                                let code = s.id().to_string().to_uppercase();
                                let change_pct = (last / pre - 1.0) * 100.0;
                                out.insert(code, json!([last, change_pct]));
                            }
                        }
                    }
                    Err(e) => {
                        if let Some(code) = err_security(&e) {
                            if let Ok(bad) = code.parse::<SecurityId>() {
                                remaining.retain(|id| *id != bad);
                                ok = false;
                                break;
                            }
                        }
                        return Err(e);
                    }
                }
            }
            if ok {
                break;
            }
        }
        Ok(out)
    })();
    let cleanup = client.close();
    match (result, cleanup) {
        (Err(e), Err(c)) => {
            eprintln!("close also failed: {c}");
            Err(e.into())
        }
        (Err(e), _) => Err(e.into()),
        (Ok(out), Err(c)) => Err(c.into()),
        (Ok(out), Ok(())) => Ok(out),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", "Usage: snap SH600000 SZ000001 ...\n\nPrint JSON {CODE: [price, changePct]} from the realtime snapshot.");
        return Ok(());
    }
    if args.is_empty() {
        println!("{{}}");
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
        println!("{{}}");
        return Ok(());
    }
    let mut last_err: Option<Box<dyn std::error::Error>> = None;
    for host in HOSTS {
        let endpoint: std::net::SocketAddr = match host.parse() {
            Ok(e) => e,
            Err(_) => continue,
        };
        match fetch_for_host(endpoint, &ids) {
            Ok(out) if !out.is_empty() => {
                println!("{}", serde_json::to_string(&Value::Object(out))?);
                return Ok(());
            }
            Ok(_) => continue,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        }
    }
    if let Some(e) = last_err {
        eprintln!("eltdx-rust-snap: all hosts failed: {e}");
    }
    println!("{{}}");
    Ok(())
}
