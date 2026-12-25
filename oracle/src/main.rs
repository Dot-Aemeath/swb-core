use std::{collections::HashMap, hint::black_box, time::Instant};
use swb_core::{
    bundle::{bundle, load_bundle},
    env::{validate_constructed_deck, Env},
    mt::Mt19937,
    search::rng::Rng,
};
mod battle;
mod lethal;
#[path = "../../../swb-core/examples/support/pool.rs"]
mod pool;
mod positions;
mod worlds;

extern "C" {
    fn swb_validate(
        meta: *const u64,
        nm: usize,
        ids: *const i64,
        ni: usize,
        classes: *const u64,
        nc: usize,
        rows: *mut u64,
        nr: usize,
        valid: *mut u8,
        nv: usize,
    ) -> u32;
    fn swb_stream(seed: u64, words: *mut u32, nw: usize, search: *mut u64, ns: usize) -> u32;
    fn swb_open(
        decks: *const i64,
        nd: usize,
        requests: *const u64,
        nq: usize,
        out: *mut u64,
        no: usize,
    ) -> u32;
    fn blood_last_trap_code() -> i32;
    fn blood_last_trap_msg() -> *const std::ffi::c_char;
}
fn checked(ok: u32) {
    let code = unsafe { blood_last_trap_code() };
    if code != 0 {
        let msg = unsafe { std::ffi::CStr::from_ptr(blood_last_trap_msg()) }.to_string_lossy();
        panic!("Blood trap {code}: {msg}");
    }
    assert_eq!(ok, 1);
}

fn streams() {
    for seed in [
        0,
        1,
        42,
        u32::MAX as u64,
        1 << 32,
        u64::MAX,
        1234567891234567,
    ] {
        let mut words = [0u32; 4096];
        let mut search = [0u64; 4096];
        unsafe {
            checked(swb_stream(
                seed,
                words.as_mut_ptr(),
                words.len(),
                search.as_mut_ptr(),
                search.len(),
            ))
        }
        let mut mt = Mt19937::new(seed);
        let mut r = Rng::new(seed);
        for i in 0..words.len() {
            assert_eq!(words[i], mt.genrand_uint32(), "MT {seed} {i}");
            assert_eq!(search[i], r.below(i % 997) as u64, "search {seed} {i}");
        }
    }
    println!("streams matched 7 x 4096 MT and bounded SplitMix draws");
}

fn opening() {
    let mut r = Rng::new(99213);
    let a = pool::deck(1, true, 3, &mut r);
    let b = pool::deck(2, true, 3, &mut r);
    let ids: Vec<_> = a.iter().chain(&b).map(|c| c.card_id).collect();
    let mut env = Env::new(a, 1, b, 2, 0);
    let mut req = vec![];
    for i in 0..256 {
        let seed = (i << 32) | (i + 123);
        req.extend([seed, 16, 16, seed, i % 16, 16, seed, i % 16, i / 16]);
    }
    let mut out = vec![0; req.len() / 3 * 82];
    unsafe {
        checked(swb_open(
            ids.as_ptr(),
            ids.len(),
            req.as_ptr(),
            req.len(),
            out.as_mut_ptr(),
            out.len(),
        ))
    }
    for (inputs, row) in req.chunks_exact(3).zip(out.chunks_exact(82)) {
        env.reset(inputs[0]).unwrap();
        for &pick in &inputs[1..] {
            if pick == 16 {
                break;
            }
            env.step(45 + pick as usize).unwrap();
        }
        assert_eq!(row[0], env.core.state.first_player() as u64);
        assert_eq!(row[1], env.core.rng.digest(), "{inputs:?}");
        for seat in 0..2 {
            let p = env.core.p(seat);
            let cards: Vec<_> = p
                .deck
                .iter()
                .map(|e| e.card.card_id as u64)
                .chain(p.hand.iter().rev().map(|h| h.definition.card_id as u64))
                .collect();
            let start = 2 + seat as usize * 40;
            assert_eq!(&row[start..start + 40], &cards, "{inputs:?}");
        }
    }
    println!("opening matched 768 deck orders and RNG digests");
}

fn catalog() -> Vec<u64> {
    let mut names = HashMap::new();
    let mut meta = vec![];
    for (i, c) in bundle().cards.iter().enumerate() {
        let name = *names.entry(c.name.as_str()).or_insert(i as u64);
        meta.extend([
            c.card_id as u64,
            name,
            c.class_id as u64,
            c.is_collectible as u64,
        ]);
    }
    meta
}

fn batch(meta: &[u64], ids: &[i64], classes: &[u64], rows: &mut [u64], valid: &mut [u8]) {
    unsafe {
        checked(swb_validate(
            meta.as_ptr(),
            meta.len(),
            ids.as_ptr(),
            ids.len(),
            classes.as_ptr(),
            classes.len(),
            rows.as_mut_ptr(),
            rows.len(),
            valid.as_mut_ptr(),
            valid.len(),
        ))
    }
}
fn decks() {
    let mut r = Rng::new(99213);
    let meta = catalog();
    let mut ids = vec![];
    let mut classes = vec![];
    for i in 0..98 {
        let class = i % 7 + 1;
        ids.extend(
            pool::deck(class, i % 2 == 0, (i % 3 + 1) as usize, &mut r)
                .iter()
                .map(|c| c.card_id),
        );
        classes.push(class as u64);
    }
    for class in 1..=7 {
        for id in bundle()
            .cards
            .iter()
            .map(|c| c.card_id)
            .chain([-1, 0, i64::MAX])
        {
            let base = (class - 1) * 40;
            ids.extend_from_within(base..base + 39);
            ids.push(id);
            classes.push(class as u64);
        }
    }
    for class in [0, 8, 1] {
        ids.extend_from_within(0..40);
        let n = ids.len();
        let card = ids[n - 40];
        ids[n - 4..].fill(card);
        classes.push(class);
    }
    let mut rows = vec![0; ids.len()];
    let mut valid = vec![0; classes.len()];
    batch(&meta, &ids, &classes, &mut rows, &mut valid);
    for (i, (&class, deck)) in classes.iter().zip(ids.chunks_exact(40)).enumerate() {
        let reference = validate_constructed_deck(deck, class as i64);
        assert_eq!(reference.is_ok(), valid[i] == 1, "{i}");
        if let Ok(cards) = reference {
            for (j, c) in cards.iter().enumerate() {
                assert_eq!(rows[i * 40 + j], c.index as u64);
            }
        }
    }
    println!("deck checks matched {} cases", classes.len());
    ids.truncate(98 * 40);
    classes.truncate(98);
    let ids = ids.repeat(32);
    let classes = classes.repeat(32);
    let mut rows = vec![0; ids.len()];
    let mut valid = vec![0; classes.len()];
    let mut expected = vec![0; ids.len()];
    let mut oracle = vec![0; classes.len()];
    let reps = 200;
    for round in 0..8 {
        for which in 0..2 {
            let rust = (round + which) % 2 == 0;
            let now = Instant::now();
            for _ in 0..reps {
                if rust {
                    for (i, (&class, deck)) in classes
                        .iter()
                        .zip(black_box(&ids).chunks_exact(40))
                        .enumerate()
                    {
                        let cards = validate_constructed_deck(deck, class as i64);
                        oracle[i] = cards.is_ok() as u8;
                        if let Ok(cards) = cards {
                            for (j, c) in cards.iter().enumerate() {
                                expected[i * 40 + j] = c.index as u64;
                            }
                        }
                    }
                    black_box((&expected, &oracle));
                } else {
                    batch(&meta, &ids, &classes, &mut rows, &mut valid);
                    black_box((&rows, &valid));
                }
            }
            let elapsed = now.elapsed().as_secs_f64();
            println!(
                "deck_batch {round} {} {:.0}",
                if rust { "rust" } else { "blood" },
                (classes.len() * reps) as f64 / elapsed
            );
        }
        assert_eq!(expected, rows);
        assert_eq!(valid, oracle);
    }
}
fn main() {
    load_bundle("../swb-core/data/bundle.json").unwrap();
    worlds::check();
    if std::env::args().any(|a|a=="--worlds"){return;}
    streams();
    opening();
    positions::check();
    battle::compare();
    decks();
}
