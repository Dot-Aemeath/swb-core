//! Rebuild PP, evolution points and Extra PP from the price shown to
//! the agent and the requests made by effects. Never read a post-action
//! balance to choose a price or decide whether to spend a reservation.
use super::*;
use swb_core::env::{CHOICE_OFFSET, EVOLVE_OFFSET, SUPER_EVOLVE_OFFSET, USE_EXTRA_PP};
use swb_core::obs_v4::{ACT_FLAG_ACTIVATE, ACT_FLAG_USES_EXTRA_PP, V4_ACTIONS_OFF};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Points {
    turns: i64,
    pp: i64,
    max: i64,
    ep: i64,
    sep: i64,
    evolved: bool,
    super_evolved: bool,
    available: bool,
    pending: bool,
    active: bool,
    uses: i64,
    refreshed: bool,
}

impl Points {
    fn actual(e: &Env, seat: i64) -> Self {
        let p = e.core.p(seat);
        Self {
            turns: p.turns_started,
            pp: p.mana,
            max: p.max_mana,
            ep: p.evolution_points,
            sep: p.super_evolution_points,
            evolved: p.evolved_this_turn,
            super_evolved: p.super_evolved_this_turn,
            available: p.extra_pp_available,
            pending: p.extra_pp_pending,
            active: p.extra_pp_active_turn.is_some(),
            uses: p.extra_pp_uses,
            refreshed: p.extra_pp_refresh_done,
        }
    }

    fn cap(&self) -> i64 {
        self.max + i64::from(self.active)
    }
    fn charge(&mut self, cost: i64, at: &str) -> bool {
        assert!((0..=self.pp).contains(&cost), "{at}: PP {} cannot pay {cost}", self.pp);
        self.pp -= cost;
        if self.pending && self.pp == 0 {
            self.pending = false;
            self.uses += 1;
            true
        } else {
            false
        }
    }

    fn open(&mut self, second: bool) -> bool {
        self.turns += 1;
        self.max = (self.max + 1).min(10);
        self.pp = self.max;
        self.evolved = false;
        self.super_evolved = false;
        if second && self.turns == 6 {
            self.refreshed = true;
            if self.uses == 1 {
                self.available = true;
                return true;
            }
        }
        false
    }
}

#[derive(Default, Debug)]
pub(super) struct Coverage {
    paid: i64,
    restored: i64,
    ramped: i64,
    ep: i64,
    sep: i64,
    activated: i64,
    refunded: i64,
    refreshed: i64,
    effect_cost: i64,
    limited: i64,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Signals {
    used: bool,
    activated: bool,
    refunded: bool,
    refreshed: bool,
    ep: bool,
    sep: bool,
    super_event: bool,
}

pub(super) struct Accounts {
    rows: [Points; 2],
    first: usize,
    turn: i64,
    expected: [Signals; 2],
}

impl Accounts {
    pub(super) fn new(e: &Env) -> Self {
        let first = e.core.state.first_player() as usize;
        let rows = std::array::from_fn(|i| Points { ep: 2, sep: 2, available: i != first, ..Default::default() });
        Self { rows, first, turn: 1, expected: Default::default() }
    }

    pub(super) fn before(&mut self, e: &mut Env, act: usize, at: &str) {
        self.check(e, at);
        self.expected = Default::default();
        let i = e.decision_player() as usize;
        let p = &mut self.rows[i];
        let signal = &mut self.expected[i];
        let mut obs = [0; OBS_V4_SIZE];
        encode_v4(e, i as i64, &mut obs).unwrap();
        let pos = V4_ACTIONS_OFF + 2 * act;
        let (cost, flags) = (i64::from(obs[pos]), obs[pos + 1]);
        if e.action_mask().unwrap()[END_TURN] {
            assert_eq!(e.action_mask().unwrap()[USE_EXTRA_PP], p.available, "{at}: reserve mask");
        }
        signal.used = p.charge(cost, at);
        assert_eq!(flags & ACT_FLAG_USES_EXTRA_PP != 0, signal.used || act == USE_EXTRA_PP, "{at}: V4 extra point flag");
        if act == USE_EXTRA_PP {
            assert!(i != self.first && p.available && !p.active && !p.pending && p.uses < 2, "{at}: reserve");
            p.available = false;
            p.pending = true;
            p.active = true;
            p.pp += 1;
            signal.activated = true;
        } else if act == END_TURN && p.pending {
            assert!(p.pp > 0, "{at}: missing reserved point");
            p.pp -= 1;
            p.pending = false;
            p.active = false;
            p.available = true;
            signal.refunded = true;
        } else if (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&act) {
            let unit = e.core.p(i as i64).board[act - EVOLVE_OFFSET].is_unit();
            assert_eq!(unit, flags & ACT_FLAG_ACTIVATE == 0, "{at}: activate flag");
            if unit {
                assert!(p.turns >= 4 + i64::from(i == self.first) && !p.evolved && p.ep > 0, "{at}: EP");
                p.ep -= 1;
                p.evolved = true;
                signal.ep = true;
            }
        } else if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&act) {
            assert!(p.turns >= 6 + i64::from(i == self.first) && !p.evolved && p.sep > 0, "{at}: SEP");
            p.sep -= 1;
            p.super_evolved = true;
            p.evolved = true;
            signal.sep = true;
            signal.super_event = true;
        }
    }

    fn advance(&mut self, turn: i64, at: &str) {
        assert_eq!(turn, self.turn + 1, "{at}: skipped turn");
        let prev = self.first ^ ((self.turn - 1) as usize % 2);
        let p = &mut self.rows[prev];
        assert!(!p.pending, "{at}: reservation survived end");
        p.pp = p.max.min(p.pp);
        p.active = false;
        self.turn = turn;
        let next = 1 - prev;
        self.expected[next].refreshed = self.rows[next].open(next != self.first);
    }

    fn check(&self, e: &Env, at: &str) {
        for (i, want) in self.rows.iter().enumerate() {
            let seat = i as i64;
            assert_eq!(want, &Points::actual(e, seat), "{at}: seat {i}, expected vs actual");
            assert_eq!(e.core.p(seat).extra_pp_active_turn, want.active.then_some(self.turn), "{at}: active turn");
            assert!((i64::from(want.pending)..=want.cap()).contains(&want.pp), "{at}: PP range for seat {i}");
        }
    }

    pub(super) fn after(&mut self, e: &Env, coverage: &mut Coverage, at: &str) {
        // The last mulligan opens turn one without incrementing the half-turn counter.
        if self.rows[self.first].turns == 0 && e.core.state.mulligan_completed() == [true, true] {
            self.rows[self.first].open(false);
        }
        let mut seen: [Signals; 2] = Default::default();
        for r in &e.core.recorded_events {
            if r.turn != self.turn {
                self.advance(r.turn, at);
            }
            let i = r.seat as usize;
            let p = &mut self.rows[i];
            let signal = &mut seen[i];
            let once = |flag: &mut bool| {
                assert!(!std::mem::replace(flag, true), "{at}: repeated {}", r.kind);
            };
            let request = || r.requested_amount.expect("missing requested amount");
            let mut check = |amount: i64| {
                assert_eq!(Some(amount), r.amount, "{at}: applied {} instead of request {}", r.kind, request());
                coverage.limited += i64::from(amount != request());
            };
            match r.kind {
                "extra_pp_used" => {
                    once(&mut signal.used);
                    coverage.paid += 1;
                }
                "extra_pp_refunded" => {
                    once(&mut signal.refunded);
                    coverage.refunded += 1;
                }
                "extra_pp_refreshed" => {
                    once(&mut signal.refreshed);
                    coverage.refreshed += 1;
                }
                "extra_pp_activated" => {
                    once(&mut signal.activated);
                    coverage.activated += 1;
                }
                "follower_evolved" | "follower_super_evolved" => match (r.kind, r.cause.as_deref()) {
                    ("follower_evolved", Some("ep")) => once(&mut signal.ep),
                    ("follower_evolved", Some("sep")) => once(&mut signal.sep),
                    ("follower_super_evolved", Some("sep")) => once(&mut signal.super_event),
                    (_, Some("effect")) => {}
                    _ => panic!("{at}: unknown evolution {r:?}"),
                },
                "mana_spent_by_effect" => {
                    check(request());
                    if p.charge(request(), at) {
                        once(&mut self.expected[i].used);
                    }
                    coverage.effect_cost += 1;
                }
                "mana_restored" => {
                    let new = (p.pp + request()).min(p.cap());
                    check(new - p.pp);
                    p.pp = new;
                    coverage.restored += 1;
                }
                "max_mana_changed" => {
                    let new = (p.max + request()).clamp(0, 10);
                    check(new - p.max);
                    p.max = new;
                    p.pp = p.pp.min(p.cap());
                    coverage.ramped += 1;
                }
                "evolution_points_restored" | "super_evolution_points_restored" => {
                    let points = if r.kind == "evolution_points_restored" {
                        coverage.ep += 1;
                        &mut p.ep
                    } else {
                        coverage.sep += 1;
                        &mut p.sep
                    };
                    let new = (*points + request()).min(2);
                    check(new - *points);
                    *points = new;
                }
                _ => {}
            }
        }
        if self.turn != e.core.turn() {
            self.advance(e.core.turn(), at);
        }
        assert_eq!(self.expected, seen, "{at}: expected vs recorded signals");
        self.check(e, at);
    }
}
