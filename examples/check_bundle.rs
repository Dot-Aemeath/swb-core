//! Check a candidate bundle without installing global rule data.
use swb_core::bundle::inspect_bundle;

fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).unwrap_or_else(|| "data/bundle.json".into());
    let report = inspect_bundle(path)?;
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(())
}
