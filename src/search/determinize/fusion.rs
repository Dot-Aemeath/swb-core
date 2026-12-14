//! The displayed form of a fusion is evidence even when the materials are
//! face down. Each stage only sees the materials consumed in that form.
use super::{bundle, deck_filter_matches, material_pool, Card, CopySelection, Env, Rng};
use crate::engine::{Engine, EngineError};
use crate::state::FusionMaterial;
use crate::types::FusionDefinition;

enum Ingredient {
    Known(Card),
    Hidden(usize),
}

struct Stage {
    form: &'static FusionDefinition,
    result: i64,
    materials: Vec<Ingredient>,
}

impl Stage {
    fn possible(&self, samples: &[Card]) -> bool {
        let mut assigned = Vec::with_capacity(self.materials.len());
        for m in &self.materials {
            match m {
                Ingredient::Known(c) => assigned.push(*c),
                Ingredient::Hidden(k) if *k < samples.len() => assigned.push(samples[*k]),
                _ => {}
            }
        }
        let outcome = Engine::fusion_transform_result(self.form, &assigned);
        if assigned.len() == self.materials.len() {
            return outcome.map_or(self.form.card_id, |r| r.card_id) == self.result;
        }
        // Adding more materials cannot undo a distinct-name threshold.
        if self.result == self.form.card_id
            && outcome.is_some_and(|r| {
                r.max_total_materials.is_none() && r.max_total_material_cost.is_none() && r.material_filter.is_none()
            })
        {
            return false;
        }
        true
    }
}

pub(super) fn check_visible(env: &Env, viewer: i64) -> Result<(), EngineError> {
    stages(env, viewer, &[]).map(drop)
}

fn stages(env: &Env, viewer: i64, private: &[&FusionMaterial]) -> Result<Vec<Stage>, EngineError> {
    let mut out = vec![];
    for owner in [viewer, 1 - viewer] {
        let p = env.core.p(owner);
        let hand = p
            .hand
            .iter()
            .filter(|h| owner == viewer || h.public_known)
            .map(|h| (h.card_id(), h.fused_material_ids.as_slice()));
        let board = p.board.iter().map(|b| (b.definition().card_id, b.fused_material_ids().as_slice()));
        for (shown, ids) in hand.chain(board).filter(|(_, ids)| !ids.is_empty()) {
            let records = env.core.fusion_material_records(owner, ids)?;
            if private.is_empty() {
                continue;
            }
            let mut rest = records.as_slice();
            while let Some(first) = rest.first() {
                let n = rest.iter().take_while(|m| m.fused_into_card_id == first.fused_into_card_id).count();
                let batch = &rest[..n];
                rest = &rest[n..];
                let Some(form) = bundle().fusion_for(first.fused_into_card_id) else { continue };
                if form.transform_results.is_empty() {
                    continue;
                }
                let result = rest.first().map_or(shown, |next| next.fused_into_card_id);
                if result != form.card_id && !form.transform_results.iter().any(|r| r.card_id == result) {
                    continue; // A later unrelated transformation is not evidence.
                }
                let materials = batch
                    .iter()
                    .map(|m| {
                        if m.owner == viewer || m.public_known {
                            Some(Ingredient::Known(m.definition))
                        } else {
                            private.iter().position(|x| x.entity_id == m.entity_id).map(Ingredient::Hidden)
                        }
                    })
                    .collect::<Option<Vec<_>>>();
                if let Some(materials) = materials {
                    if materials.iter().any(|m| matches!(m, Ingredient::Hidden(_))) {
                        out.push(Stage { form, result, materials });
                    }
                }
            }
        }
    }
    Ok(out)
}

// All current transforming forms use token-only materials. A copied subject
// may refer to the same sacrifice as its original, so solve the visible
// stages together, in public consumption order. Never read a private result.
pub(super) fn condition_on_forms(
    env: &Env,
    viewer: i64,
    indices: &[usize],
    samples: &mut [Card],
    fixed: &[(usize, Card)],
    rng: &mut Rng,
) -> Result<(), EngineError> {
    let p = env.core.p(1 - viewer);
    let private: Vec<_> = indices.iter().map(|&i| &p.fusion_materials[i]).collect();
    // Even a face-up subject with no private materials must have a complete
    // public history. Never inspect hidden opponents' subjects to check it.
    let constraints = stages(env, viewer, &private)?;
    if constraints.iter().all(|s| s.possible(samples)) {
        return Ok(());
    }
    let domains = private
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if fixed.iter().any(|(index, _)| *index == indices[i]) {
                return Ok(vec![samples[i]]);
            }
            if !constraints.iter().any(|s| s.materials.iter().any(|x| matches!(x, Ingredient::Hidden(k) if *k==i))) {
                return Ok(vec![samples[i]]);
            }
            let f = &bundle()
                .fusion_for(m.fused_into_card_id)
                .ok_or_else(|| EngineError::Internal("Missing fusion form".into()))?
                .material_filter;
            let mut choices: Vec<_> = m
                .copy_source
                .iter()
                .flat_map(|s| s.candidates.iter().copied())
                .filter(|&c| deck_filter_matches(f, c))
                .collect();
            if choices.is_empty() {
                choices = material_pool(f, p.class_id);
            }
            rng.shuffle(&mut choices);
            let mut domain = vec![samples[i]];
            for c in choices {
                if !domain.contains(&c) {
                    domain.push(c);
                }
            }
            Ok(domain)
        })
        .collect::<Result<Vec<_>, EngineError>>()?;

    fn fit(stages: &[Stage], slots: &[&FusionMaterial], domains: &[Vec<Card>], samples: &mut [Card], i: usize) -> bool {
        if i == slots.len() {
            return true;
        }
        let old = samples[i];
        for &c in &domains[i] {
            if let Some(s) = slots[i]
                .copy_source
                .as_deref()
                .filter(|s| matches!(s.selection, CopySelection::Group(_)) && !s.candidates.is_empty())
            {
                let used = (0..i)
                    .filter(|&j| {
                        samples[j] == c && slots[j].copy_source.as_ref().is_some_and(|t| t.selection == s.selection)
                    })
                    .count();
                if used >= s.candidates.iter().filter(|&&x| x == c).count() {
                    continue;
                }
            }
            samples[i] = c;
            if stages.iter().all(|s| s.possible(&samples[..=i])) && fit(stages, slots, domains, samples, i + 1) {
                return true;
            }
        }
        samples[i] = old;
        false
    }
    fit(&constraints, &private, &domains, samples, 0);
    Ok(())
}
