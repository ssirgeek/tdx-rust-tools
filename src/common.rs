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

/// True when the caller asked for usage text (`--help` / `-h`) anywhere
/// on the command line. Checked before any network access so help never
/// touches a quote server.
pub fn wants_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "--help" || a == "-h")
}

/// Normalize a ratio to percentage points: fractions (0.0193) scale by
/// 100, values already in points (1.93) pass through.
pub fn pct_points(value: f64, is_fraction: bool) -> f64 {
    if is_fraction {
        value * 100.0
    } else {
        value
    }
}

/// Normalize a quantity to lots (1 lot = 100 shares).
pub fn lots(value: f64, is_lots: bool) -> f64 {
    if is_lots {
        value
    } else {
        value / 100.0
    }
}

/// Normalize a quantity to shares.
pub fn shares(value: f64, is_lots: bool) -> f64 {
    if is_lots {
        value * 100.0
    } else {
        value
    }
}

pub fn ratio_to_pct(r: eltdx::Ratio) -> f64 {
    pct_points(
        r.value().as_f64(),
        matches!(r.unit(), RatioUnit::Fraction),
    )
}

/// Quantity -> lots (1 lot = 100 shares). K-line / minute volumes arrive
/// in Lots; share counts arrive in Shares.
pub fn qty_to_lots(q: eltdx::Quantity) -> f64 {
    lots(q.value().as_f64(), matches!(q.unit(), QuantityUnit::Lots))
}

pub fn qty_to_shares(q: eltdx::Quantity) -> f64 {
    shares(q.value().as_f64(), matches!(q.unit(), QuantityUnit::Lots))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn help_flags_are_detected_anywhere() {
        assert!(wants_help(&args(&["--help"])));
        assert!(wants_help(&args(&["SH600000", "-h"])));
        assert!(!wants_help(&args(&["SH600000", "SZ000001"])));
        assert!(!wants_help(&args(&[])));
    }

    #[test]
    fn pct_points_scales_only_fractions() {
        assert!((pct_points(0.0193, true) - 1.93).abs() < 1e-12);
        assert_eq!(pct_points(1.93, false), 1.93);
        assert_eq!(pct_points(0.0, true), 0.0);
        assert!((pct_points(-0.05, true) + 5.0).abs() < 1e-12);
    }

    #[test]
    fn lots_and_shares_round_trip() {
        assert_eq!(lots(12_300.0, false), 123.0);
        assert_eq!(lots(123.0, true), 123.0);
        assert_eq!(shares(123.0, true), 12_300.0);
        assert_eq!(shares(12_300.0, false), 12_300.0);
        assert_eq!(shares(lots(45_600.0, false), true), 45_600.0);
    }

    #[test]
    fn hosts_are_parseable_socket_addrs() {
        for host in HOSTS {
            assert!(host.parse::<std::net::SocketAddr>().is_ok(), "{host}");
        }
    }
}
