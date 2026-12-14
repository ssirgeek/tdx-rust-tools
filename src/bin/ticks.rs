//! ticks: per-"trade" records (0x0FC5 today / 0x0FC6 history) via the eltdx
//! Rust SDK. Usage: ticks [YYYY-MM-DD] CODE [CODE...]
//!   No date = today (0x0FC5). With a date = that day's history (0x0FC6).
//! Output: JSONL on stdout, one line per record:
//!   {"code","date","t","price","vol","oc","side","status","kind"}
//!   t = HH:MM label; vol = lots (手）; oc = order_count (trades merged
//!   into this record); side = buy|sell|neutral|status_N; kind =
//!   trade|opening_match|auction_snapshot.
//! NOTE (verified 2026-11-19 on sz002242): these records are 3-second
//! aggregates, NOT individual trades — oc sums to the day's trade count
//! (351,127 on 2026-11-19), and vol/amt totals match the daily bar. Do
//! NOT bucket these rows as if they were single trades: the TDX app's
//! 成交分布 table is built from true per-trade ticks, which no free
//! history feed returns.
//! Exit 0 always on the output path; failures logged to stderr.
#[path = "../common.rs"]
mod common;

use eltdx::types::{MarketDateChoice, TradeEventKind, TradeQuery, TradeSide};
use eltdx::{SecurityId, TradingDate};
use serde_json::json;

fn parse_date(s: &str) -> Option<TradingDate> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    TradingDate::new(
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    )
    .ok()
}

fn side_str(s: TradeSide) -> String {
    match s {
        TradeSide::Buy => "buy".to_string(),
        TradeSide::Sell => "sell".to_string(),
        TradeSide::Neutral => "neutral".to_string(),
        TradeSide::Status(n) => format!("status_{n}"),
        _ => "unknown".to_string(),
    }
}

fn kind_str(k: TradeEventKind) -> &'static str {
    match k {
        TradeEventKind::Trade => "trade",
        TradeEventKind::OpeningMatch => "opening_match",
        TradeEventKind::AuctionSnapshot => "auction_snapshot",
        _ => "unknown",
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if common::wants_help(&args) {
        println!("{}", "Usage: ticks [YYYY-MM-DD] CODE [CODE...]\n\nPrint tick records as JSONL. No date means today. Records are\n3-second aggregates, not individual trades.");
        return Ok(());
    }
    let (date_s, code_args): (Option<String>, Vec<String>) = match args.first() {
        Some(first) if parse_date(first).is_some() => (Some(first.clone()), args[1..].to_vec()),
        _ => (None, args),
    };
    if code_args.is_empty() {
        eprintln!("ticks: usage: ticks [YYYY-MM-DD] CODE [CODE...]");
        return Ok(());
    }
    let query = match &date_s {
        Some(d) => TradeQuery::new()
            .with_date(MarketDateChoice::Date(parse_date(d).unwrap()))?,
        None => TradeQuery::new(),
    };
    let mut codes: Vec<String> = code_args.iter().map(|c| c.to_uppercase()).collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes.iter().filter_map(|c| c.parse().ok()).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let date_label = date_s.clone().unwrap_or_else(|| "today".to_string());
    let mut total = 0usize;
    let result = common::try_hosts(|client| {
        let options = common::options();
        for id in &ids {
            let page = client.trades().collect(id, &query, &options)?;
            let code = id.to_string().to_uppercase();
            for t in page.ticks().items() {
                let (h, m, _s) = match t.time().clock() {
                    Some(c) => c,
                    None => continue,
                };
                println!(
                    "{}",
                    json!({
                        "code": code,
                        "date": date_label,
                        "t": format!("{h:02}:{m:02}"),
                        "price": t.price().as_f64(),
                        "vol": common::qty_to_lots(t.volume()),
                        "oc": t.order_count(),
                        "side": side_str(t.side()),
                        "status": t.status_raw(),
                        "kind": kind_str(t.kind()),
                    })
                );
                total += 1;
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(Some(()))
    });
    if let Err(e) = result {
        eprintln!("ticks: all hosts failed: {e}");
    }
    eprintln!("ticks: {total} records for {date_label}");
    Ok(())
}
