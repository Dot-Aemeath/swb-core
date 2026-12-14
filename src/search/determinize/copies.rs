//! Non-deck draws must come from publicly possible candidates. The
//! sampler never accepts the actual identity as a fallback.
use super::*;

pub(super) fn sample_private(
    source: Option<&Arc<CopySource>>,
    belief: &PublicBelief<'_>,
    class_id: i64,
    rng: &mut Rng,
) -> Card {
    if let Some(c) = source.map(|s| &s.candidates).filter(|c| !c.is_empty()) {
        return c[rng.below(c.len())];
    }
    let pooled = match belief {
        PublicBelief::Pool(by_class) => by_class.get(&class_id).filter(|c| !c.is_empty()).map(|c| c[rng.below(c.len())]),
        PublicBelief::Arch(by_class) => by_class.get(&class_id).filter(|p| !p.class_pool.is_empty()).map(|p| {
            let fw: Vec<f64> = p.class_pool.iter().map(|(_, x)| *x).collect();
            p.class_pool[rng.weighted(&fw)].0
        }),
    };
    pooled.unwrap_or_else(|| {
        let pool = class_pool(class_id);
        pool[rng.below(pool.len())]
    })
}

/// Sample once per effect, using one entry per physical candidate (duplicate
/// definitions are significant). Group IDs are only used for equality. The
/// order of sampling follows the visible slots, never a hash table's order.
fn sample_groups(
    p: &PlayerState,
    copies: &[usize],
    materials: &[usize],
    class_id: i64,
    rng: &mut Rng,
) -> (HashMap<i64, Card>, HashMap<i64, usize>) {
    let members = || {
        copies
            .iter()
            .filter_map(|&i| {
                let c = &p.hand[i];
                Some((c.entity_id, c.copy_source.as_deref()?, None))
            })
            .chain(materials.iter().filter_map(|&i| {
                let m = &p.fusion_materials[i];
                let filter = bundle().fusion_for(m.fused_into_card_id).map(|d| &d.material_filter);
                Some((m.entity_id, m.copy_source.as_deref()?, filter))
            }))
    };
    let mut samples = HashMap::new();
    let mut positions = HashMap::new();
    for (id, s, _) in members() {
        if !matches!(s.selection, CopySelection::Group(_)) || s.candidates.is_empty() || samples.contains_key(&id) {
            continue;
        }
        let mut order: Vec<usize> = (0..s.candidates.len()).collect();
        rng.shuffle(&mut order);
        if !s.candidate_exits.is_empty() && CopySource::reserve_exits(&mut order, &s.candidate_exits) {
            rng.shuffle(&mut order);
        }
        let mut pool: Vec<_> = order.iter().map(|&i| s.candidates[i]).collect();
        let (ids, filters): (Vec<_>, Vec<_>) =
            members().filter(|(_, other, _)| other.selection == s.selection).map(|(id, _, f)| (id, f)).unzip();
        debug_assert!(pool.len() >= ids.len());
        if filters.iter().any(Option::is_some) {
            let needs: Vec<_> = filters.into_iter().enumerate().map(|(i, f)| (i, Requirement::Material(f))).collect();
            fit_evidence(&mut pool, &needs, class_id, None, None, rng);
        }
        for (k, (id, c)) in ids.into_iter().zip(pool).enumerate() {
            // A material filter can reorder the shuffled candidates.
            // Carry a physical index even for two copies of one name.
            if let Some(pos) = order[k..].iter().position(|&i| s.candidates[i] == c) {
                order.swap(k, k + pos);
                positions.insert(id, order[k]);
            }
            samples.insert(id, c);
        }
    }
    (samples, positions)
}

pub(super) struct CopyDraw {
    pub card: Card,
    pub runtime: Option<CopyRuntime>,
    pub materials: Vec<i64>,
}
#[derive(Default)]
pub(super) struct Copies {
    pub hand: Vec<CopyDraw>,
    pub materials: Vec<Card>,
}

pub(super) fn draw(
    w: &mut Env,
    slots: &Slots,
    pool: &[Card],
    belief: &PublicBelief<'_>,
    rng: &mut Rng,
) -> Result<Copies, EngineError> {
    let (opp, class_id) = (slots.opp, slots.class_id);
    let viewer = 1 - opp;
    let Slots { private_copies, private_mats, hidden, hidden_mats, linked_slots, linked_materials, .. } = slots;
    if private_copies.is_empty() && private_mats.is_empty() {
        fusion::check_visible(w, viewer)?;
        return Ok(Copies::default());
    }
    let mut copy_samples = Vec::with_capacity(private_copies.len());
    let mut mat_samples = Vec::with_capacity(private_mats.len());
    let p = w.core.p(opp);
    let source_class = |s: Option<&Arc<CopySource>>| {
        s.and_then(|s| s.candidate_owner).map_or(class_id, |owner| w.core.player_classes[owner as usize])
    };
    let (mut sampled, mut positions) = sample_groups(p, private_copies, private_mats, class_id, rng);
    // A later leftmost copy can point at a linked card. That slot
    // has no independent draw in the pool, so resolve the same row
    // here that will be installed into the hand below.
    for &(i, ref link) in linked_slots {
        let card = match *link {
            LinkedCard::Shown(card) => card,
            LinkedCard::Peer(j) => hidden
                .iter()
                .position(|&k| k == j)
                .and_then(|idx| pool.get(idx))
                .copied()
                .ok_or_else(|| EngineError::Internal("Missing sampled source for a linked copy".into()))?,
        };
        sampled.insert(p.hand[i].entity_id, card);
    }
    // A deterministic copy refers to an earlier position. Resolve the
    // link only after anonymous transforms have been relocated. Never
    // look up the real face-down identity to resolve a missing source.
    let linked = |id, source: Option<&Arc<CopySource>>, known: &HashMap<i64, Card>| match source?.selection {
        CopySelection::Group(_) => known.get(&id).copied(),
        CopySelection::Slot(eid) => known
            .get(&eid)
            .copied()
            .or_else(|| hidden.iter().position(|&i| p.hand[i].entity_id == eid).map(|i| pool[i]))
            .or_else(|| {
                hidden_mats
                    .iter()
                    .position(|&i| p.fusion_materials[i].entity_id == eid)
                    .map(|i| pool[slots.materials_at + i])
            }),
        CopySelection::Independent => None,
    };
    for &i in private_copies {
        let c = &p.hand[i];
        let source = c.copy_source.as_ref();
        let mut pos = source.and_then(|s| match s.selection {
            CopySelection::Slot(id) => positions.get(&id).copied(),
            CopySelection::Group(_) => positions.get(&c.entity_id).copied(),
            CopySelection::Independent => None,
        });
        let draw = linked(c.entity_id, source, &sampled).unwrap_or_else(|| {
            if let Some(s) = source.filter(|s| !s.candidates.is_empty()) {
                let k = rng.below(s.candidates.len());
                pos = Some(k);
                s.candidates[k]
            } else {
                sample_private(source, belief, source_class(source), rng)
            }
        });
        if let Some(k) = pos {
            positions.insert(c.entity_id, k);
        }
        let base = source.and_then(|s| {
            let k = pos?;
            if s.candidate_owner != Some(viewer) || s.candidates.get(k) != Some(&draw) {
                return None;
            }
            s.candidate_runtime.get(k).cloned()
        });
        sampled.insert(c.entity_id, draw);
        let materials = base
            .iter()
            .flat_map(|r| &r.material_refs)
            .filter_map(|&(other, sequence)| {
                w.core
                    .p(viewer ^ i64::from(other))
                    .fusion_materials
                    .iter()
                    .find(|m| m.consumed_sequence == sequence)
                    .map(|m| m.entity_id)
            })
            .collect();
        copy_samples.push(CopyDraw { card: draw, runtime: base, materials });
    }
    for &i in private_mats {
        let m = &p.fusion_materials[i];
        let source = m.copy_source.as_ref();
        if let Some(&(_, c)) = linked_materials.iter().find(|(index, _)| *index == i) {
            sampled.insert(m.entity_id, c);
            mat_samples.push(c);
            continue;
        }
        let mut sample = linked(m.entity_id, source, &sampled)
            .unwrap_or_else(|| sample_private(source, belief, source_class(source), rng));
        if let Some(def) = bundle().fusion_for(m.fused_into_card_id) {
            let f = &def.material_filter;
            if !deck_filter_matches(f, sample) {
                let mut choices: Vec<_> = m
                    .copy_source
                    .iter()
                    .flat_map(|s| s.candidates.iter().copied())
                    .filter(|&c| deck_filter_matches(f, c))
                    .collect();
                if choices.is_empty() {
                    choices = material_pool(f, class_id);
                }
                if !choices.is_empty() {
                    sample = choices[rng.below(choices.len())];
                }
            }
        }
        mat_samples.push(sample);
    }
    fusion::condition_on_forms(w, viewer, private_mats, &mut mat_samples, linked_materials, rng)?;
    for CopyDraw { runtime, .. } in &mut copy_samples {
        if let Some(r) = runtime {
            for m in &mut r.mods.cost_modifiers {
                m.modifier_id = w.core.allocate_modifier_id();
            }
            for m in &mut r.mods.stat_modifiers {
                m.modifier_id = w.core.allocate_modifier_id();
            }
        }
    }
    Ok(Copies { hand: copy_samples, materials: mat_samples })
}
