//! Reproducible paired benchmarks. Build both implementations first.
//! Run from the V2 crate root, sequentially on the same machine. Preserve
//! every measured sample, including slow runs, and keep warmups separate.
//! Each build directory contains native/swb_core.pyd (or .so), bench,
//! and workloads. Both native modules must use the same Python ABI.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

type Metrics = BTreeMap<String, f64>;
struct Sample {
    counters: Value,
    metrics: Metrics,
    raw: String,
}

fn run(mut command: Command) -> String {
    let output = command.output().unwrap_or_else(|err| panic!("{command:?}: {err}"));
    assert!(
        output.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn subset(row: &Value, keys: &[&str]) -> Value {
    let mut out = json!({});
    for k in keys {
        assert!(!row[*k].is_null(), "missing {k}");
        out[*k] = row[*k].clone();
    }
    out
}

fn batch(dir: &Path, threads: usize, steps: usize, format: &str) -> Sample {
    let mut c = Command::new(env::var_os("PYTHON").unwrap_or_else(|| "python".into()));
    c.args(["-B", "tools/rl_bench.py", "--module-dir"]).arg(dir.join("native")).args([
        "--obs-format",
        format,
        "--envs",
        "2048",
        "--threads",
        &threads.to_string(),
        "--steps",
        &steps.to_string(),
        "--repeat",
        "1",
    ]);
    let raw = run(c);
    let rows: Vec<Value> = serde_json::from_str(&raw).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["threads"], threads);
    assert_eq!(row["steps"], steps * 2048);
    assert_eq!(row["episodes_total"], row["episodes_finished"]);
    assert_eq!(row["error_codes_last_step"], json!([2048, 0, 0, 0]));
    assert_eq!(row["obs_format"], format);
    assert_eq!(row["error_codes_all_steps"], json!([steps * 2048, 0, 0, 0]));
    let counters = subset(
        row,
        &[
            "obs_format",
            "envs",
            "threads",
            "steps",
            "episodes_total",
            "episodes_finished",
            "error_codes_all_steps",
            "error_codes_last_step",
        ],
    );
    let mut metrics = Metrics::new();
    for name in ["steps_per_sec", "engine_steps_per_sec", "episodes_per_sec"] {
        metrics.insert(name.into(), row[name].as_f64().unwrap());
    }
    Sample { counters, metrics, raw }
}

fn cpu_metric(key: &str) -> bool {
    matches!(key, "cpu_secs" | "steps_per_cpu_sec" | "cpu_us_per_step" | "clone_cpu_us")
}

fn parse_timing(key: &str, value: &str) -> Value {
    // Older Linux runs emitted non-JSON inf or NaN for unavailable clocks.
    if cpu_metric(key) && matches!(value, "inf" | "NaN" | "null") {
        return Value::Null;
    }
    serde_json::from_str(value).unwrap_or_else(|_| panic!("bad metric {key}={value}"))
}

fn rust_case(dir: &Path, kind: &str, size: usize) -> Sample {
    let mut c = Command::new(dir.join(format!("{kind}{}", env::consts::EXE_SUFFIX)));
    c.arg("data/bundle.json");
    let mut metrics = Metrics::new();
    let mut counters = json!({});
    let raw = match kind {
        "bench" => {
            c.arg("data/decks/fixtures.json").arg(size.to_string());
            let raw = run(c);
            let mut row = json!({});
            for kv in raw.split_whitespace() {
                if let Some((k, v)) = kv.trim_matches(['(', ')']).split_once('=') {
                    row[k] = parse_timing(k, v);
                }
            }
            assert_eq!(row["errors"], 0);
            assert_eq!(row["games"], size);
            counters = subset(&row, &["games", "steps", "errors", "n", "fp_bytes"]);
            for name in ["steps_per_wall_sec", "steps_per_cpu_sec", "clone_wall_us", "clone_cpu_us", "mask_us_per_step"] {
                if cpu_metric(name) && row[name].as_f64().is_none_or(|v| v == 0.0) {
                    continue;
                }
                metrics.insert(name.into(), row[name].as_f64().unwrap());
            }
            raw
        }
        "workloads" => {
            c.arg(size.to_string());
            let raw = run(c);
            let rows: Vec<Value> = raw.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
            assert_eq!(rows.len(), 3);
            for row in &rows {
                let name = row["kind"].as_str().unwrap();
                let keys: &[&str] = match name {
                    "rotation" => {
                        assert_eq!(row["truncated"], 0);
                        for k in ["obs3_oracle_ns", "obs4_ns", "mask_ns", "clone_drop_ns", "apply_ns"] {
                            metrics.insert(k.into(), row[k].as_f64().unwrap());
                        }
                        &["games", "steps", "events", "truncated", "digest"]
                    }
                    "search" => {
                        assert_eq!(row["errors"], 0);
                        &["positions", "expanded", "evaluated", "leaves", "lethal_nodes", "errors", "digest"]
                    }
                    "decks" => &["rounds", "digest"],
                    _ => panic!("unknown row {row}"),
                };
                assert!(counters[name].is_null());
                counters[name] = subset(row, keys);
                metrics.insert(format!("{name}_per_sec"), row["per_sec"].as_f64().unwrap());
            }
            raw
        }
        _ => panic!("unknown benchmark {kind}"),
    };
    Sample { counters, metrics, raw }
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    (sorted[(n - 1) / 2] + sorted[n / 2]) * 0.5
}
fn describe(mut data: Vec<f64>) -> Value {
    data.sort_by(f64::total_cmp);
    json!({"min":data[0],"median":median(&data),"max":data[data.len()-1]})
}

fn summarize(first: &[Metrics], second: &[Metrics]) -> Value {
    let mut summary = json!({});
    for name in first[0].keys() {
        if cpu_metric(name) && first.iter().chain(second).any(|s| !s.contains_key(name)) {
            continue;
        }
        let a: Vec<_> = first.iter().map(|s| s[name]).collect();
        let b: Vec<_> = second.iter().map(|s| s[name]).collect();
        let latency = name.ends_with("_ns") || name.ends_with("_us") || name == "mask_us_per_step";
        let improvement = |a: f64, b: f64| 100.0 * (b / a - 1.0) * if latency { -1.0 } else { 1.0 };
        let deltas: Vec<_> = a.iter().zip(b.iter()).map(|(&x, &y)| improvement(x, y)).collect();
        let wins = deltas.iter().filter(|&&d| d > 0.).count();
        let at_least_five = deltas.iter().filter(|&&d| d >= 5.).count();
        let (left, right) = (describe(a), describe(b));
        summary[name] = json!({
            "reference":left,"candidate":right,
            "improvement_pct":improvement(left["median"].as_f64().unwrap(),right["median"].as_f64().unwrap()),
            "paired_improvement_pct":describe(deltas),"wins":wins,"at_least_five_pct":at_least_five,
            "lower_is_better":latency
        });
    }
    summary
}

fn main() {
    let args: Vec<_> = env::args().collect();
    assert_eq!(args.len(), 7, "compare REFERENCE CANDIDATE NEW_LOG_DIR rl1|rl16|v4-rl1|v4-rl16|bench|workloads PAIRS SIZE");
    let dirs = [Path::new(&args[1]), Path::new(&args[2])];
    assert_ne!(dirs[0].canonicalize().unwrap(), dirs[1].canonicalize().unwrap());
    let log = Path::new(&args[3]);
    let kind = args[4].as_str();
    let pairs = args[5].parse::<usize>().unwrap();
    let size = args[6].parse::<usize>().unwrap();
    assert!(pairs > 0 && size > 0);
    fs::create_dir(log).expect("use a new output directory");
    let mut file = File::create_new(log.join("runs.jsonl")).unwrap();
    let mut counters = None;
    let mut data: [Vec<Metrics>; 2] = Default::default();
    for round in 0..=pairs {
        let warm = round == 0;
        let order = if round % 2 == 1 { [0, 1] } else { [1, 0] };
        for i in order {
            let dir = dirs[i];
            let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
            let sample = match kind {
                "rl1" => batch(dir, 1, size, "v3"),
                "rl16" => batch(dir, 16, size, "v3"),
                "v4-rl1" => batch(dir, 1, size, "v4"),
                "v4-rl16" => batch(dir, 16, size, "v4"),
                "bench" | "workloads" => rust_case(dir, kind, size),
                _ => panic!("unsupported experiment {kind}"),
            };
            let name = ["reference", "candidate"][i];
            let row = json!({"epoch":time,"pair":round,"warmup":warm,"build":name,"dir":dir,
                "kind":kind,"size":size,"counters":sample.counters,"metrics":sample.metrics,"raw":sample.raw});
            writeln!(file, "{row}").unwrap();
            file.flush().unwrap();
            assert_eq!(
                counters.get_or_insert_with(|| sample.counters.clone()),
                &sample.counters,
                "workload mismatch, pair {round}"
            );
            assert!(sample.metrics.values().all(|&x| x > 0.0 && x.is_finite()), "bad timing, pair {round}");
            println!("{kind} {round}/{pairs} {name} {}", row["metrics"]);
            if !warm {
                data[i].push(sample.metrics);
            }
        }
    }
    let summary = summarize(&data[0], &data[1]);
    let result = json!({"kind":kind,"pairs":pairs,"size":size,"counters":counters,"metrics":summary});
    fs::write(log.join("summary.json"), serde_json::to_string_pretty(&result).unwrap()).unwrap();
    println!("{result}");
    if matches!(kind, "rl1" | "rl16" | "v4-rl1" | "v4-rl16")
        && summary["steps_per_sec"]["improvement_pct"].as_f64().unwrap() < 5.0
    {
        eprintln!("batch throughput improvement below 5%");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_cpu_time_never_becomes_a_throughput() {
        for s in ["inf", "NaN", "null"] {
            assert!(parse_timing("steps_per_cpu_sec", s).is_null());
        }
        let wall = Metrics::from([("steps_per_wall_sec".into(), 5.)]);
        let mut both = wall.clone();
        both.insert("steps_per_cpu_sec".into(), 7.);
        for (a, b) in [(&wall, &both), (&both, &wall)] {
            let summary = summarize(std::slice::from_ref(a), std::slice::from_ref(b));
            assert_eq!(summary["steps_per_wall_sec"]["improvement_pct"], 0.);
            assert!(summary.get("steps_per_cpu_sec").is_none());
        }
    }
}
