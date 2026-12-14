//! Progress that cannot be inferred from the number of consumed cards.
//! The material owner and the current holder can differ after copying.
use crate::bundle::bundle;
use crate::state::{FusionMaterial, GameState};
use crate::types::{ExprType, Trigger};

fn visible<'a>(state: &'a GameState, viewer: i64, ids: &'a [i64]) -> impl Iterator<Item = &'a FusionMaterial> {
    ids.iter().filter_map(move |id| {
        state
            .players
            .iter()
            .flat_map(|p| p.fusion_materials.iter())
            .find(|m| m.entity_id == *id && (m.owner == viewer || m.public_known))
    })
}

fn counts_names(cid: i64) -> bool {
    [Trigger::Fanfare, Trigger::Play, Trigger::Evolve, Trigger::SuperEvolve].into_iter().any(|trigger| {
        bundle()
            .operations_for(cid, trigger)
            .iter()
            .any(|op| op.amount_expr.as_ref().is_some_and(|x| x.etype == ExprType::SourceFusionDistinctNameCount))
    })
}

pub(crate) fn progress(state: &GameState, viewer: i64, cid: i64, ids: &[i64]) -> u8 {
    if ids.is_empty() {
        return 0;
    }
    let Some(form) = bundle().fusion_for(cid) else {
        return 0;
    };
    if form.transform_results.iter().any(|r| r.min_distinct_material_cards.is_some()) {
        // Artifact Alpha needs one of each, so a count of one would not
        // distinguish which material can finish Omega. Ignore earlier forms.
        let mut mask = 0;
        for m in visible(state, viewer, ids).filter(|m| m.fused_into_card_id == cid || m.fused_into_card_id == 0) {
            if let Some(j) = form.material_filter.card_ids.iter().take(3).position(|id| *id == m.definition.card_id) {
                mask |= 1 << j;
            }
        }
        return mask;
    }
    if !counts_names(cid) {
        return 0;
    }
    // Match name identity, including reprints. Unseen copies provide
    // no additional evidence about the number of distinct names.
    let mut names = [0; 7];
    let mut n = 0;
    for m in visible(state, viewer, ids) {
        if !names[..n].contains(&m.definition.name_index) {
            names[n] = m.definition.name_index;
            n += 1;
            if n == names.len() {
                break;
            }
        }
    }
    n as u8
}

pub(crate) fn hand(state: &GameState, viewer: i64) -> [u8; 9] {
    let mut marks = [0; 9];
    let hand = &state.players[viewer as usize].hand;
    for (mark, c) in marks.iter_mut().zip(hand) {
        *mark = progress(state, viewer, c.card_id(), &c.fused_material_ids);
    }
    let Some(req) = state.pending_choice().filter(|r| r.player_index == viewer) else {
        return marks;
    };
    let Some(subject) = req.fusion_source_slot(hand).map(|i| &hand[i]) else {
        return marks;
    };
    if !counts_names(subject.card_id()) {
        return marks;
    }
    let ids = &subject.fused_material_ids;
    if visible(state, viewer, ids).count() != ids.len() {
        return marks;
    }
    // Alert the chooser to a *new* name. Earlier picks in this request
    // are not yet in the material list, but are already duplicates.
    for (mark, c) in marks.iter_mut().zip(hand) {
        if !req.options.iter().any(|o| o.entity_id == Some(c.entity_id)) {
            continue;
        }
        let name = c.definition.name_index;
        let prior = visible(state, viewer, ids).any(|m| m.definition.name_index == name);
        let chosen = hand.iter().any(|other| {
            other.definition.name_index == name && req.selected_options.iter().any(|o| o.entity_id == Some(other.entity_id))
        });
        *mark = u8::from(!prior && !chosen);
    }
    marks
}
