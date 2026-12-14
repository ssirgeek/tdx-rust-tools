//! Shared helpers for the eltdx-rust-market binaries (bars / minutes /
//! profiles). Mirrors the client/host handling in main.rs: try the
//! known-good 7709 hosts in order, 30s timeouts, JSON on stdout.
//! Included via `#[path = "../common.rs"] mod common;` so existing
//! binaries are untouched.
use eltdx::{FinanceField, FinanceValue, OperationOptions, QuantityUnit, RatioUnit, TdxClient};
use std::time::Duration;

pub const HOSTS: &[&str] = &[
    "116.205.183.150:7709",
    "116.205.171.132:7709",
    "111.230.186.52:7709",
];

pub fn options() -> OperationOptions {
    OperationOptions::default().with_timeout(Duration::from_secs(30))
}

pub fn client_for(endpoint: std::net::SocketAddr) -> eltdx::Result<TdxClient> {
    TdxClient::builder()
        .endpoints(vec![endpoint])
        .pool_size(1)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(30))
        .build()
}

pub fn ratio_to_pct(r: eltdx::Ratio) -> f64 {
    match r.unit() {
        RatioUnit::Fraction => r.value().as_f64() * 100.0,
        _ => r.value().as_f64(),
    }
}

/// Quantity -> lots (1 lot = 100 shares). K-line / minute volumes arrive
/// in Lots; share counts arrive in Shares.
pub fn qty_to_lots(q: eltdx::Quantity) -> f64 {
    match q.unit() {
        QuantityUnit::Lots => q.value().as_f64(),
        _ => q.value().as_f64() / 100.0,
    }
}

pub fn qty_to_shares(q: eltdx::Quantity) -> f64 {
    match q.unit() {
        QuantityUnit::Lots => q.value().as_f64() * 100.0,
        _ => q.value().as_f64(),
    }
}

pub fn fin_f64(fin: &eltdx::FinanceRecord, field: FinanceField) -> Option<f64> {
    match fin.value(field)? {
        FinanceValue::PerShare(p) => Some(p.as_f64()),
        FinanceValue::Shares(q) => Some(qty_to_shares(q)),
        FinanceValue::Money(a) => Some(a.value().as_f64()),
        FinanceValue::Count(v) => Some(v),
        FinanceValue::Unclassified { value, .. } => Some(value as f64),
        _ => None,
    }
}

pub fn err_security(e: &eltdx::Error) -> Option<String> {
    // Walk the error chain looking for the ("security", CODE) context
    // that require_precision attaches when a code has no data at all
    // (e.g. SH920309). Mirrors the Python helper's MissingCodesError retry.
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

/// Try each host in order; `f` gets a live client and returns Some(output)
/// on success. Returns the last error, if any.
pub fn try_hosts<T, F>(mut f: F) -> Result<T, Box<dyn std::error::Error>>
where
    F: FnMut(&TdxClient) -> Result<Option<T>, Box<dyn std::error::Error>>,
{
    let mut last_err: Option<Box<dyn std::error::Error>> = None;
    for host in HOSTS {
        let endpoint: std::net::SocketAddr = match host.parse() {
            Ok(e) => e,
            Err(_) => continue,
        };
        let client = match client_for(endpoint) {
            Ok(c) => c,
            Err(e) => {
                last_err = Some(e.into());
                continue;
            }
        };
        match f(&client) {
            Ok(Some(out)) => {
                let _ = client.close();
                return Ok(out);
            }
            Ok(None) => {
                let _ = client.close();
                continue;
            }
            Err(e) => {
                last_err = Some(e);
                let _ = client.close();
                continue;
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "all hosts failed".into()))
}
