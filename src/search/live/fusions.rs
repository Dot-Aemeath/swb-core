//! A sacrifice is consumed once. Its subject may leave play, change form,
//! or be copied to either side without consuming the material again.
use super::*;
use std::collections::HashMap;
use std::sync::Arc;

pub(in crate::search) fn material(m: &FusionMaterial, owner: &PlayerState, holder: i64, viewer: i64) -> LiveMaterial {
    let seen = m.owner == viewer || m.public_known;
    let copy = m.copy_source.as_deref().filter(|_| !m.public_known);
    let from_viewer = copy.is_some_and(|s| s.candidate_owner == Some(viewer));
    let copy_group = copy.filter(|s| matches!(s.selection, CopySelection::Group(_))).and_then(|s| {
        owner
            .fusion_materials
            .iter()
            .find(|other| !other.public_known && other.copy_source.as_ref().is_some_and(|x| x.selection == s.selection))
            .map(|other| other.consumed_sequence)
    });
    LiveMaterial {
        card: seen.then_some(m.definition.card_id),
        into_card: m.fused_into_card_id,
        public_known: m.public_known,
        sequence: m.consumed_sequence,
        other_owner: m.owner != holder,
        copy_candidates: copy.map(|s| {
            if from_viewer || s.candidate_owner.is_none() {
                s.candidates.iter().map(|c| c.card_id).collect()
            } else {
                vec![]
            }
        }),
        from_viewer,
        from_opponent: copy.is_some_and(|s| s.candidate_owner == Some(1 - viewer)),
        candidate_exits: copy.filter(|_| from_viewer).map_or_else(Vec::new, |s| s.candidate_exits.clone()),
        copy_group,
    }
}

pub(super) fn spent(env: &Env, pi: i64, viewer: i64) -> Vec<LiveMaterial> {
    let visible = |id| {
        env.core.state.players.iter().enumerate().any(|(seat, p)| {
            p.hand.iter().any(|h| (seat as i64 == viewer || h.public_known) && h.fused_material_ids.contains(&id))
                || p.board.iter().any(|b| b.fused_material_ids().contains(&id))
        })
    };
    let p = env.core.p(pi);
    p.fusion_materials.iter().filter(|m| !visible(m.entity_id)).map(|m| material(m, p, pi, viewer)).collect()
}

// Only sequences within one owner join references. Game entity IDs come
// from the new engine and never appear in the wire format.
#[derive(Default)]
struct Records {
    by_sequence: HashMap<(i64, i64), (i64, LiveMaterial)>,
}

impl Records {
    fn attach(&mut self, env: &mut Env, pi: i64, target: i64, m: &LiveMaterial) -> Result<i64, String> {
        let form = bundle().fusion_for(m.into_card).ok_or("invalid fusion form")?;
        let owner =
            if m.sequence == 0 && !m.public_known { i64::from(m.card.is_none()) } else { pi ^ i64::from(m.other_owner) };
        if m.sequence < 0
            || (m.card.is_none() && (m.public_known || owner == 0))
            || (m.card.is_some() && !m.public_known && owner != 0)
            || (m.public_known && m.copy_candidates.is_some())
            || ((m.from_viewer || m.from_opponent || m.copy_group.is_some()) && m.copy_candidates.is_none())
            || (m.from_opponent && (m.from_viewer || m.copy_candidates.as_ref().is_some_and(|v| !v.is_empty())))
            || !m.candidate_exits.is_empty()
                && (!m.from_viewer
                    || m.copy_group.is_none()
                    || !CopySource::valid_exits(m.copy_candidates.as_ref().map_or(0, Vec::len), &m.candidate_exits))
            || m.copy_group.is_some_and(|n| n < 1 || n > m.sequence)
        {
            return Err("invalid fusion material visibility".into());
        }
        if m.sequence > 0 {
            let mut normalized = m.clone();
            normalized.other_owner = false;
            if let Some((eid, previous)) = self.by_sequence.get(&(owner, m.sequence)) {
                if &normalized != previous || target == 0 {
                    return Err("conflicting fusion material references".into());
                }
                return Ok(*eid);
            }
        }
        let definition = match m.card {
            Some(id) => card(id)?,
            None => *super::super::determinize::material_pool(&form.material_filter, env.core.p(owner).class_id)
                .first()
                .ok_or("no compatible fusion material")?,
        };
        if !crate::eval::deck_filter_matches(&form.material_filter, definition) {
            return Err("material does not match its fusion form".into());
        }
        let copy_source = match &m.copy_candidates {
            Some(pool) => Some(Arc::new(CopySource {
                // Negative anchors are local to this owner's material list.
                // Runtime entity IDs and hand group anchors are positive.
                selection: m.copy_group.map_or(CopySelection::Independent, |n| CopySelection::Group(-n)),
                candidates: ids(pool)?,
                candidate_runtime: vec![],
                candidate_exits: m.candidate_exits.clone(),
                folded_discount: None,
                exact_enemy_copy: false,
                candidate_owner: if m.from_opponent { Some(1) } else { m.from_viewer.then_some(0) },
                anonymous_slot: false,
                anonymous_width: None,
                modifier_floor: env.core.next_modifier_id,
                known_before: Vec::new(),
                public_boosts: 0,
                evolutions_base: 0,
            })),
            None => None,
        };
        let entity_id = env.core.state.allocate_entity_id();
        if m.sequence > 0 {
            let mut normalized = m.clone();
            normalized.other_owner = false;
            self.by_sequence.insert((owner, m.sequence), (entity_id, normalized));
        }
        let p = env.core.pm(owner);
        hist_mut(&mut p.fusion_materials).push(FusionMaterial {
            definition,
            entity_id,
            owner,
            consumed_sequence: m.sequence,
            fused_into_entity_id: target,
            fused_into_card_id: m.into_card,
            origin: if copy_source.is_some() {
                origin_for_added_card(definition)
            } else if definition.is_token() {
                CardOrigin::Token
            } else {
                CardOrigin::Deck
            },
            source_origin: None,
            inherited_material_ids: vec![],
            public_known: m.public_known,
            copy_source,
        });
        Ok(entity_id)
    }
}

pub(super) fn restore(env: &mut Env, spec: &LiveSpec, turn: i64) -> Result<(), String> {
    let mut records = Records::default();
    for (pi, side) in [(0, &spec.me), (1, &spec.opp)] {
        for f in &side.fusions {
            let p = env.core.p(pi);
            let target = match f.zone {
                ListenerZone::Hand => p.hand.get(f.slot).filter(|c| c.fused_material_ids.is_empty()).map(|c| c.entity_id),
                ListenerZone::Board => {
                    p.board.get(f.slot).filter(|c| c.fused_material_ids().is_empty()).map(BoardCard::entity_id)
                }
                ListenerZone::LeaderArea => None,
            }
            .ok_or("invalid or repeated fusion target")?;
            if f.materials.is_empty() {
                return Err("fusion needs at least one material".into());
            }
            let mut ids = Vec::with_capacity(f.materials.len());
            for m in &f.materials {
                let id = records.attach(env, pi, target, m)?;
                if ids.contains(&id) {
                    return Err("duplicate fusion material on one subject".into());
                }
                ids.push(id);
            }
            let p = env.core.pm(pi);
            if f.zone == ListenerZone::Hand {
                let h = &mut p.hand[f.slot];
                h.fused_material_ids = ids;
                if f.used_this_turn {
                    h.fusion_used_turn = Some(turn);
                }
            } else {
                *p.board[f.slot].fused_material_ids_mut() = ids;
            }
        }
    }
    for (pi, side) in [(0, &spec.me), (1, &spec.opp)] {
        for m in &side.spent_materials {
            if m.other_owner {
                return Err("spent material belongs on its owner's side".into());
            }
            records.attach(env, pi, 0, m)?;
        }
    }
    for p in &mut env.core.state.players {
        if !p.fusion_materials.is_empty() {
            hist_mut(&mut p.fusion_materials).sort_by_key(|m| (m.consumed_sequence == 0, m.consumed_sequence));
        }
        for m in p.fusion_materials.iter() {
            let Some(s) = m.copy_source.as_deref() else { continue };
            let CopySelection::Group(anchor) = s.selection else { continue };
            let mut size = 0;
            for other in p.fusion_materials.iter() {
                let Some(t) = other.copy_source.as_deref().filter(|t| t.selection == s.selection) else { continue };
                if (size == 0 && other.consumed_sequence != -anchor)
                    || s.candidate_owner != t.candidate_owner
                    || s.candidates != t.candidates
                    || s.candidate_exits != t.candidate_exits
                {
                    return Err("inconsistent fusion copy group".into());
                }
                size += 1;
            }
            if !s.candidates.is_empty() && size + s.candidate_exits.len() > s.candidates.len() {
                return Err("too many copied materials".into());
            }
        }
        if !p.fusion_materials.is_empty() {
            for (i, m) in hist_mut(&mut p.fusion_materials).iter_mut().enumerate() {
                m.consumed_sequence = i as i64 + 1;
            }
        }
        p.next_fusion_sequence = p.fusion_materials.len() as i64 + 1;
        for entry in p.hand_links.iter().flatten() {
            if let HandLink::Fused(seq, id) = entry {
                let m = p
                    .fusion_materials
                    .iter()
                    .find(|m| m.consumed_sequence == *seq && !m.public_known)
                    .ok_or("invalid hidden material sequence")?;
                let form = bundle().fusion_for(m.fused_into_card_id).ok_or("invalid fusion form")?;
                if let Some(id) = id {
                    if !crate::eval::deck_filter_matches(&form.material_filter, card(*id)?) {
                        return Err("linked material does not match its fusion form".into());
                    }
                }
            }
        }
    }
    Ok(())
}
