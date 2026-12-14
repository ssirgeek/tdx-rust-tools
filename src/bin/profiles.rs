//! profiles: share counts + names for codes via the eltdx Rust SDK
//! (stock_profile_table, finance record).
//! Usage: profiles SH600000 SZ000001 ...
//! Prints JSON {CODE: {"name","total_shares","circ_shares"}} on stdout.
//! Shares are in shares (not lots). Codes without a finance record are
//! omitted; codes with no data at all are retried out of the batch
//! (same MissingCodesError-style retry as the Python helper).
//! Exit 0 always on the output path; "{}" when every host fails.
#[path = "../common.rs"]
mod common;

use eltdx::{FinanceField, ProfileQuery, SecurityId};
use serde_json::{json, Map, Value};

fn fetch(
    client: &eltdx::TdxClient,
    ids: &[SecurityId],
) -> Result<Option<Map<String, Value>>, Box<dyn std::error::Error>> {
    let options = common::options();
    let mut remaining: Vec<SecurityId> = ids.to_vec();
    let mut out: Map<String, Value> = Map::new();
    for _ in 0..5 {
        if remaining.is_empty() {
            break;
        }
        match client
            .helpers()
            .stock_profile_table(&remaining, &ProfileQuery::default(), &options)
        {
            Ok(table) => {
                for p in table.rows() {
                    let fin = p.finance();
                    let total = fin.and_then(|f| common::fin_f64(f, FinanceField::TotalShares));
                    let circ =
                        fin.and_then(|f| common::fin_f64(f, FinanceField::CirculatingShares));
                    let mut row = Map::new();
                    row.insert(
                        "name".into(),
                        p.name().map_or(Value::Null, |n| json!(n)),
                    );
                    row.insert(
                        "total_shares".into(),
                        total.map_or(Value::Null, |v| json!(v)),
                    );
                    row.insert(
                        "circ_shares".into(),
                        circ.map_or(Value::Null, |v| json!(v)),
                    );
                    out.insert(p.id().to_string().to_uppercase(), Value::Object(row));
                }
                break;
            }
            Err(e) => {
                if let Some(code) = common::err_security(&e) {
                    if let Ok(bad) = code.parse::<SecurityId>() {
                        remaining.retain(|id| *id != bad);
                        continue;
                    }
                }
                return Err(e.into());
            }
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if common::wants_help(&args) {
        println!("{}", "Usage: profiles SH600000 SZ000001 ...\n\nPrint JSON {CODE: {name, total_shares, circ_shares}}; shares are\nin shares, not lots.");
        return Ok(());
    }
    let mut codes: Vec<String> = args.iter().map(|c| c.to_uppercase()).collect();
    codes.sort();
    codes.dedup();
    let ids: Vec<SecurityId> = codes.iter().filter_map(|c| c.parse().ok()).collect();
    if ids.is_empty() {
        println!("{{}}");
        return Ok(());
    }
    match common::try_hosts(|client| fetch(client, &ids)) {
        Ok(out) => {
            println!("{}", serde_json::to_string(&Value::Object(out))?);
            Ok(())
        }
        Err(e) => {
            eprintln!("profiles: all hosts failed: {e}");
            println!("{{}}");
            Ok(())
        }
    }
}
