//! Rebuild a search world from one seat's information. Public beliefs
//! and diagnostic information bounds have separate draw paths. A sampled
//! world invalidates its decision identity before control returns.

use std::collections::HashMap;
use std::sync::Arc;

use crate::bundle::{bundle, Card};
use crate::engine::EngineError;
use crate::env::Env;
use crate::eval::deck_filter_matches;
use crate::state::*;
use crate::types::DeckFilter;

use super::rng::Rng;

mod belief;
mod constructed;
mod copies;
mod deck;
mod evidence;
mod fusion;
mod oracle;
mod redraw;
mod sample;
mod slots;

use belief::{class_pool, PublicBelief};
pub use belief::{ArchEntry, ArchPosterior, Belief, SharedBelief, DECK_SIZE};
use evidence::{fit_evidence, Requirement};
pub use oracle::{
    hidden_hand_indices, hidden_material_indices, private_non_deck_hand_indices, private_non_deck_material_indices,
};
pub(super) use redraw::apply_known_grants;
use slots::{LinkedCard, Slots};

/// Only the public subject and its material rule constrain a missing card.
/// Some tribes (Treasure, Artifact) contain tokens exclusively.
pub(super) fn material_pool(filter: &DeckFilter, class_id: i64) -> Vec<Card> {
    let mut pool: Vec<_> = bundle().cards.iter().filter(|c| deck_filter_matches(filter, c)).collect();
    let in_class = |c: &Card| c.is_collectible && (c.class_id == 0 || c.class_id == class_id);
    if pool.iter().any(in_class) {
        pool.retain(in_class);
    }
    pool
}
/// Public evidence survives determinization. Secret removals, transforms and
/// burned draws provide no evidence about the identity of the removed card.
pub fn revealed(env: &Env, owner: i64) -> HashMap<i64, u32> {
    let mut seen = HashMap::new();
    for c in env.core.p(owner).revealed_cards.iter() {
        *seen.entry(c.card_id).or_default() += 1;
    }
    seen
}

/// Both players' public actions may affect the sample. The original
/// opponent deck, unknown hand identities and hidden RNG are available
/// only through the explicit diagnostic beliefs.
pub fn determinize(env: &Env, viewer: i64, belief: &Belief, rng: &mut Rng) -> Result<Env, EngineError> {
    if !matches!(viewer, 0 | 1) {
        return Err(EngineError::Illegal("viewer must be 0 or 1".into()));
    }
    let mut world = env.clone();
    let public = match belief {
        Belief::Cheat => {
            fusion::check_visible(&world, viewer)?;
            return Ok(world);
        }
        Belief::Oracle => {
            fusion::check_visible(&world, viewer)?;
            oracle::resample(&mut world, 1 - viewer, rng);
            None
        }
        Belief::Pool(cards) => Some(PublicBelief::Pool(cards)),
        Belief::Arch(arch) => Some(PublicBelief::Arch(arch)),
    };
    if let Some(public) = public {
        let opp = 1 - viewer;
        redact_and_redraw(&mut world, opp, &public, rng)?;
        // Permuting the same bag must not depend on the actual draw order.
        world.core.pm(viewer).deck.sort_unstable_by(|a, b| a.public_cmp(b, viewer));
    }
    world.core.resample_hand_listeners(1 - viewer);
    rng.shuffle(&mut world.core.pm(viewer).deck);
    world.core.rng.seed(rng.next_u64());
    world.invalidate_decision();
    Ok(world)
}

fn redact_and_redraw(world: &mut Env, opponent: i64, belief: &PublicBelief<'_>, rng: &mut Rng) -> Result<(), EngineError> {
    // Draws and linked copies may refer to either publicly known class.
    if world.core.player_classes.iter().any(|&id| class_pool(id).is_empty())
        || belief.allowed_cards(world.core.p(opponent).class_id).is_some_and(<[_]>::is_empty)
    {
        return Err(EngineError::Illegal("No public cards for this belief".into()));
    }
    redraw::public_provenance(world, opponent);
    let slots = Slots::collect(world, opponent, belief, rng)?;
    let mut draws = sample::draw(world, &slots, belief, rng);
    let copies = copies::draw(world, &slots, &draws.pool, belief, rng)?;
    redraw::install(world, slots, &mut draws, copies, belief, rng);
    Ok(())
}
