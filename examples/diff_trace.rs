//! Single-source regression trace. Build the same file against both
//! engines. A first different row identifies the seed and decision to
//! replay. Never use the private diagnostics to choose an action.
use std::collections::hash_map::DefaultHasher;
#[path = "support/path.rs"]
mod path;
#[path = "support/status.rs"]
mod status;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use swb_core::bundle::load_bundle;
use swb_core::env::Env;
use swb_core::fingerprint::replay_fingerprint;
use swb_core::obs::{encode_oracle, encode_v3_with_page, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use swb_core::obs_v4::{encode_oracle_v4, encode_v4, OBS_V4_SIZE, ORACLE_V4_SIZE};
use swb_core::search::hash::{public_key, state_key};

fn digest<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn encodings(e: &mut Env) -> [u64; 4] {
    let mut public3 = [0u8; OBS_V3_SIZE * 2];
    let mut public4 = [0u8; OBS_V4_SIZE * 2];
    let mut oracle3 = [0u8; ORACLE_OBS_SIZE * 2];
    let mut oracle4 = [0u8; ORACLE_V4_SIZE * 2];
    for seat in [0, 1] {
        let span = |size| seat * size..(seat + 1) * size;
        let who = seat as i64;
        encode_v3_with_page(&e.core, who, e.graveyard_page, &mut public3[span(OBS_V3_SIZE)]).unwrap();
        encode_v4(e, who, &mut public4[span(OBS_V4_SIZE)]).unwrap();
        encode_oracle(&e.core, who, &mut oracle3[span(ORACLE_OBS_SIZE)]).unwrap();
        encode_oracle_v4(&e.core, who, false, &mut oracle4[span(ORACLE_V4_SIZE)]).unwrap();
    }
    [digest(&public3), digest(&public4), digest(&oracle3), digest(&oracle4)]
}

fn run(w: &mut impl Write, seed: u64, rotation: bool, interval: usize) -> io::Result<()> {
    // Explicit opt-in for synthetic diagnostics only. An engine fingerprint
    // contains hidden zones and must never be used as a public observation.
    let detail = std::env::var("SWB_TRACE_STEP").ok().map(|s| s.parse::<usize>().expect("SWB_TRACE_STEP"));
    let (mut e, mut gen) = path::position(seed, rotation);
    for step in 0usize.. {
        let stop = e.truncated || e.core.terminated();
        let mask = e.action_mask().unwrap();
        let act = path::action(seed, step, &mask, stop, &mut gen);
        let [p3, p4, o3, o4] = encodings(&mut e);
        let events = serde_json::to_vec(&e.core.recorded_events).unwrap();
        let pending = status::waiting(&e.core.state);
        if detail == Some(step) {
            eprintln!("{}", replay_fingerprint(&e));
        }
        let fp = if interval > 0 && (stop || step % interval == 0 || pending) {
            digest(&serde_json::to_vec(&replay_fingerprint(&e)).unwrap())
        } else {
            0
        };
        let st = &e.core.state;
        writeln!(w,"{seed},{step},{},{},{act},{},{},{},{},{:016x},{p3:016x},{p4:016x},{o3:016x},{o4:016x},{:016x},{:016x},{:016x},{:016x},{:016x},{fp:016x}",
            st.turn(),e.decision_player(),pending as u8,status::winner(st).unwrap_or(-1),e.truncated as u8,e.core.recorded_events.len(),
            digest(&mask),digest(&events),digest(&e.core.rng.state_words()),state_key(&e),public_key(&e,0),public_key(&e,1))?;
        if stop {
            break;
        }
        e.core.recorded_events.clear();
        e.step(act as usize).unwrap_or_else(|err| panic!("seed={seed}, step={step}, action={act}: {err}"));
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 6, "diff_trace BUNDLE FIRST_SEED GAMES full|rotation FINGERPRINT_INTERVAL (0 disables)");
    load_bundle(&args[1]).unwrap();
    let seed = args[2].parse::<u64>().unwrap();
    let n = args[3].parse::<u64>().unwrap();
    let rotation = match args[4].as_str() {
        "rotation" => true,
        "full" => false,
        _ => panic!("choose full or rotation"),
    };
    let interval = args[5].parse::<usize>().unwrap();
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out,"seed,step,turn,actor,action,choice,winner,truncated,event_count,mask,v3,v4,oracle3,oracle4,events,rng,state_key,public_0,public_1,fingerprint")?;
    for i in seed..seed + n {
        run(&mut out, i, rotation, interval)?;
    }
    out.flush()
}
