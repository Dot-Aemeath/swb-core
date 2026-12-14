//! Hand-built positions for behavioural probes.
//!
//! A scenario starts a normal game (filler decks, fixed seed), resolves the
//! mulligan with keep-all, then overwrites the board, hands, leaders, mana
//! and evolution resources. Board units use vanilla bodies with explicit
//! stats and keywords, so no listener registration is skipped. Probe
//! positions are search inputs only; they are not differential fixtures.

use serde::Deserialize;

use crate::bundle::{bundle, Card};
use crate::engine::Engine;
use crate::env::Env;
use crate::state::*;

use super::live::{make_unit, LiveUnit};

#[derive(Deserialize, Debug, Clone)]
pub struct UnitSpec {
    /// Card for the body; default: a vanilla follower of the owner's class.
    pub card: Option<i64>,
    pub atk: i64,
    pub hp: i64,
    /// False models a fresh summon. Storm, Rush and evolution still apply.
    #[serde(default = "yes")]
    pub can_attack: bool,
    #[serde(default)]
    pub kw: Vec<String>,
    #[serde(default)]
    pub evolved: bool,
    #[serde(default)]
    pub super_evolved: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Debug, Clone)]
pub struct SideSpec {
    pub class_id: i64,
    #[serde(default = "twenty")]
    pub hp: i64,
    #[serde(default)]
    pub pp: i64,
    #[serde(default)]
    pub max_pp: Option<i64>,
    #[serde(default)]
    pub evo: i64,
    #[serde(default)]
    pub super_evo: i64,
    #[serde(default)]
    pub turns_started: Option<i64>,
    #[serde(default)]
    pub hand: Vec<i64>,
    #[serde(default)]
    pub deck: Vec<i64>,
    #[serde(default)]
    pub board: Vec<UnitSpec>,
}

fn twenty() -> i64 {
    20
}

#[derive(Deserialize, Debug, Clone)]
pub struct ScenarioSpec {
    #[serde(default)]
    pub seed: u64,
    #[serde(default = "eight")]
    pub turn: i64,
    pub me: SideSpec,
    pub opp: SideSpec,
}

fn eight() -> i64 {
    8
}

fn vanilla_for(class_id: i64) -> Result<Card, String> {
    let b = bundle();
    let mut best: Option<Card> = None;
    for &id in &b.vanilla_card_ids {
        if let Some(c) = b.card(id) {
            if c.is_follower
                && (c.class_id == class_id || c.class_id == 0)
                && best.is_none_or(|x| {
                    (x.class_id != class_id && c.class_id == class_id) || c.card_id < x.card_id && x.class_id == c.class_id
                })
            {
                best = Some(c);
            }
        }
    }
    best.ok_or_else(|| format!("no vanilla follower for class {class_id}"))
}

fn filler_deck(class_id: i64) -> Result<Vec<Card>, String> {
    Ok(vec![vanilla_for(class_id)?; 40])
}

fn card(id: i64) -> Result<Card, String> {
    bundle().card(id).ok_or_else(|| format!("unknown card id {id}"))
}

fn apply_side(env: &mut Env, pi: i64, s: &SideSpec) -> Result<(), String> {
    super::live::check_zone_sizes(s.hand.len(), s.board.len())?;
    let body = vanilla_for(s.class_id)?;
    let hand: Vec<Card> = s.hand.iter().map(|&i| card(i)).collect::<Result<_, _>>()?;
    let deck: Vec<Card> = if s.deck.is_empty() {
        filler_deck(s.class_id)?[..20].to_vec()
    } else {
        s.deck.iter().map(|&i| card(i)).collect::<Result<_, _>>()?
    };
    let mut new_hand = vec![];
    for c in hand {
        let eid = env.core.state.allocate_entity_id();
        new_hand.push(Engine::make_hand_card(c, eid, CardOrigin::Deck, None, &[]));
    }
    let mut new_board = vec![];
    for u in &s.board {
        let unit = LiveUnit {
            card: u.card.unwrap_or(body.card_id),
            atk: u.atk,
            hp: u.hp,
            summoned_this_turn: !u.can_attack,
            evolved: u.evolved,
            super_evolved: u.super_evolved,
            kw: u.kw.clone(),
            ..Default::default()
        };
        new_board.push(make_unit(env, &unit)?);
    }
    let p = env.core.pm(pi);
    p.hand = new_hand;
    p.board = new_board;
    p.deck = deck.into_iter().map(DeckEntry::plain).collect();
    p.health = s.hp;
    p.max_mana = s.max_pp.unwrap_or(s.pp);
    p.mana = s.pp;
    p.evolution_points = s.evo;
    p.super_evolution_points = s.super_evo;
    if let Some(t) = s.turns_started {
        p.turns_started = t;
    }
    p.evolved_this_turn = false;
    p.super_evolved_this_turn = false;
    p.cards_played_this_turn = 0;
    Ok(())
}

/// Builds the position with `me` = player 0 to act in its main phase.
pub fn build(spec: &ScenarioSpec) -> Result<Env, String> {
    let deck_a = filler_deck(spec.me.class_id)?;
    let deck_b = filler_deck(spec.opp.class_id)?;
    let mut env = Env::new(deck_a, spec.me.class_id, deck_b, spec.opp.class_id, spec.seed);
    super::live::prepare_position(&mut env, spec.seed, 0, spec.turn)?;
    let half = (spec.turn + 1) / 2;
    let mut me = spec.me.clone();
    me.turns_started = me.turns_started.or(Some(half));
    let mut opp = spec.opp.clone();
    opp.turns_started = opp.turns_started.or(Some(half));
    apply_side(&mut env, 0, &me)?;
    apply_side(&mut env, 1, &opp)?;
    env.invalidate_decision();
    Ok(env)
}
