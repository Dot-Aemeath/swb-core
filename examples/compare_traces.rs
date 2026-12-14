//! Streaming comparison of two diff_trace runs. Reports the first
//! divergent decision and the preceding action without printing private
//! cards, random state, or observations. Exit 0 = equal, 1 = different,
//! 2 = malformed/incomplete input.
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    env,
    fs::File,
    io::{BufRead, BufReader},
    process::ExitCode,
};

const HEADER:&str="seed,step,turn,actor,action,choice,winner,truncated,event_count,mask,v3,v4,oracle3,oracle4,events,rng,state_key,public_0,public_1,fingerprint";

#[derive(Debug, Serialize, Default)]
struct Coverage {
    games: u64,
    decisions: u64,
    choices: u64,
    events: u64,
    truncated: u64,
    fingerprints: u64,
    winners: [u64; 2],
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Decision {
    seed: u64,
    step: u64,
    turn: u64,
    actor: usize,
    action: i32,
}

struct Row<'a> {
    key: Decision,
    choice: bool,
    winner: i32,
    truncated: bool,
    events: u64,
    detail: bool,
    line: &'a str,
}

fn row(line: &str) -> Option<Row<'_>> {
    let mut fields = line.split(',');
    let mut next = || fields.next();
    let seed = next()?.parse().ok()?;
    let step = next()?.parse().ok()?;
    let turn = next()?.parse().ok()?;
    let actor = next()?.parse().ok()?;
    let action = next()?.parse().ok()?;
    let flag = |s: &str| match s {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    let choice = flag(next()?)?;
    let winner = next()?.parse().ok()?;
    let truncated = flag(next()?)?;
    let events = next()?.parse().ok()?;
    if actor > 1 || !(-1..=1).contains(&winner) || !(-1..112).contains(&action) {
        return None;
    }
    let mut detail = false;
    for i in 0..11 {
        let h = next()?;
        if h.len() != 16 || !h.as_bytes().iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        if i == 10 {
            detail = h != "0000000000000000";
        }
    }
    if next().is_some() {
        return None;
    }
    Some(Row { key: Decision { seed, step, turn, actor, action }, choice, winner, truncated, events, detail, line })
}

fn read<'a>(input: &mut impl BufRead, buf: &'a mut String) -> Result<Option<&'a str>, String> {
    buf.clear();
    match input.read_line(buf) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(buf.trim_end_matches(['\r', '\n']))),
        Err(e) => Err(e.to_string()),
    }
}

fn compare(mut left: impl BufRead, mut right: impl BufRead) -> Result<Value, String> {
    let (mut a, mut b) = (String::new(), String::new());
    if read(&mut left, &mut a)? != Some(HEADER) || read(&mut right, &mut b)? != Some(HEADER) {
        return Err("expected two diff_trace CSV headers".into());
    }
    let mut prev: Option<Decision> = None;
    let mut counts = Coverage::default();
    for number in 2u64.. {
        let x = read(&mut left, &mut a)?;
        let y = read(&mut right, &mut b)?;
        if x.is_none() && y.is_none() {
            if prev.is_none_or(|last| last.action != -1) {
                return Err("empty or unfinished trace".into());
            }
            return Ok(json!({"equal":true,"rows":number-2,"coverage":counts}));
        }
        let parse = |line, side: &str| {
            let current = row(line).ok_or_else(|| format!("malformed {side} row at line {number}"))?;
            let k = current.key;
            let follows = match prev {
                None => k.step == 0,
                Some(p) if p.action == -1 => k.step == 0 && Some(k.seed) == p.seed.checked_add(1),
                Some(p) => k.seed == p.seed && Some(k.step) == p.step.checked_add(1),
            };
            if !follows {
                return Err(format!("missing or repeated {side} decision at line {number}"));
            }
            Ok(current)
        };
        let Some(x) = x else {
            return Err(format!("reference ends before candidate at line {number}"));
        };
        let Some(y) = y else {
            return Err(format!("candidate ends before reference at line {number}"));
        };
        let r = parse(x, "reference")?;
        if x != y {
            let c = parse(y, "candidate")?;
            let changed: Vec<_> = HEADER
                .split(',')
                .zip(r.line.split(',').zip(c.line.split(',')))
                .filter(|(_, (l, r))| l != r)
                .map(|(n, _)| n)
                .collect();
            return Ok(json!({"equal":false,"line":number,"reference":r.key,"candidate":c.key,
                "previous":prev,"fields":changed,"matched":counts}));
        }
        let k = r.key;
        counts.events += r.events;
        counts.choices += u64::from(r.choice);
        counts.fingerprints += u64::from(r.detail);
        if k.action == -1 {
            counts.games += 1;
            counts.truncated += u64::from(r.truncated);
            if r.winner >= 0 {
                counts.winners[r.winner as usize] += 1;
            }
        } else {
            counts.decisions += 1;
        }
        prev = Some(k);
    }
    Err("trace exceeds line counter".into())
}

fn run() -> Result<Value, String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [a, b] = args.as_slice() else { return Err("usage: compare_traces REFERENCE.csv CANDIDATE.csv".into()) };
    let open = |p| File::open(p).map(BufReader::new).map_err(|e| e.to_string());
    compare(open(a)?, open(b)?)
}

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            if report["equal"] == true {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn trace() -> String {
        let row = ",ffffffffffffffff".repeat(11);
        format!("{HEADER}\n11,0,1,0,18,1,-1,0,3{row}\n11,1,1,0,-1,0,0,0,2{row}\n")
    }

    #[test]
    fn complete_trace_matches_with_different_newlines() {
        let s = trace();
        let r = compare(s.as_bytes(), s.replace('\n', "\r\n").as_bytes()).unwrap();
        assert_eq!(r["equal"], true);
        assert_eq!(r["coverage"]["events"], 5);
        assert_eq!(r["coverage"]["games"], 1);
        assert_eq!(r["coverage"]["decisions"], 1);
    }

    #[test]
    fn first_difference_names_the_preceding_action() {
        let s = trace();
        let changed = s.replace(",-1,0,0,0,2,", ",-1,0,1,0,4,");
        let r = compare(s.as_bytes(), changed.as_bytes()).unwrap();
        assert_eq!(r["equal"], false);
        assert_eq!(r["fields"], json!(["winner", "event_count"]));
        assert_eq!(r["reference"]["step"], 1);
        assert_eq!(r["previous"]["action"], 18);
        assert!(!r.to_string().contains("ffffffffffffffff"));
    }

    #[test]
    fn equal_but_empty_truncated_or_discontinuous_inputs_fail() {
        let s = trace();
        for bad in [
            HEADER.to_owned(),
            s.lines().take(2).collect::<Vec<_>>().join("\n"),
            s.replace("11,1,1,", "11,3,1,"),
            s.replacen("ffffffffffffffff", "bad", 1),
        ] {
            assert!(compare(bad.as_bytes(), bad.as_bytes()).is_err());
            assert!(compare(s.as_bytes(), bad.as_bytes()).is_err());
        }
    }
}
