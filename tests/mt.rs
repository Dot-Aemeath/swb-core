use serde_json::Value;
use swb_core::mt::Mt19937;

fn u(v: &Value) -> u64 {
    v.as_u64().unwrap()
}

#[test]
fn search_digest_tracks_draws_block_changes_and_restores() {
    let mut rng = Mt19937::new(42);
    let check = |r: &Mt19937| {
        let expected =
            r.state_words().into_iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ x).wrapping_mul(0x0100_0000_01b3));
        assert_eq!(expected, r.digest());
    };
    check(&rng);
    for _ in 0..1250 {
        rng.genrand_uint32();
        check(&rng);
    }
    let words = rng.state_words();
    rng.seed_words(&[3, 8, 11]);
    check(&rng);
    rng.set_state_words(&words);
    check(&rng);
    rng.seed(7);
    check(&rng);
}

#[test]
fn cpython_vectors() {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mt_vectors.json")).unwrap();
    let data: Value = serde_json::from_str(&raw).unwrap();
    for case in data["cases"].as_array().unwrap() {
        let seed = u(&case["seed"]);
        let mut r = Mt19937::new(seed);
        for v in case["u32"].as_array().unwrap() {
            assert_eq!(r.getrandbits(32), u(v), "seed {seed} u32");
        }
        for p in case["bits"].as_array().unwrap() {
            assert_eq!(r.getrandbits(u(&p[0]) as u32), u(&p[1]), "seed {seed} bits {p}");
        }
        for p in case["randbelow"].as_array().unwrap() {
            assert_eq!(r.randbelow(u(&p[0])), u(&p[1]), "seed {seed} randbelow {p}");
        }
        for p in case["randrange"].as_array().unwrap() {
            assert_eq!(r.randrange(u(&p[0]) as i64) as u64, u(&p[1]));
        }
        for p in case["randint"].as_array().unwrap() {
            assert_eq!(r.randint(u(&p[0]) as i64, u(&p[1]) as i64) as u64, u(&p[2]));
        }
        let mut s: Vec<u64> = (0..40).collect();
        r.shuffle(&mut s);
        assert_eq!(s, case["shuffle40"].as_array().unwrap().iter().map(u).collect::<Vec<_>>());
        let mut s: Vec<u64> = (0..5).collect();
        r.shuffle(&mut s);
        assert_eq!(s, case["shuffle5"].as_array().unwrap().iter().map(u).collect::<Vec<_>>());
        for p in case["choice"].as_array().unwrap() {
            let items: Vec<u64> = (0..u(&p[0])).collect();
            assert_eq!(*r.choice(&items), u(&p[1]));
        }
        for p in case["sample"].as_array().unwrap() {
            let got = r.sample_indices(u(&p[0]) as usize, u(&p[1]) as usize);
            let want: Vec<usize> = p[2].as_array().unwrap().iter().map(|v| u(v) as usize).collect();
            assert_eq!(got, want, "seed {seed} sample {}", p);
        }
        for v in case["random_bits"].as_array().unwrap() {
            assert_eq!(r.random().to_bits(), u(v));
        }
        let st: Vec<u64> = case["state"].as_array().unwrap().iter().map(u).collect();
        assert_eq!(r.state_words(), st, "seed {seed} state");
    }
}
