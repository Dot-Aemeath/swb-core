//! Draw a physical prior, assign public tutor constraints, then replay
//! deck changes. Only the resulting definitions and modifiers are applied.
use super::*;
pub(super) struct Draws {
    pub pool: Vec<Card>,
    pub mods: Vec<Option<Box<DeckMods>>>,
}

fn prior(w: &Env, slots: &Slots, belief: &PublicBelief<'_>, rng: &mut Rng) -> Vec<Card> {
    let (opp, class_id, count) = (slots.opp, slots.class_id, slots.count);
    let p = w.core.p(opp);
    // Reserve the original multiset first. Adding ten cards to a known
    // 40-card deck does not make a library entry ten cards short.
    let demand = if p.initial_deck_size == Some(crate::env::CONSTRUCTED_DECK_SIZE) {
        count.min(crate::env::CONSTRUCTED_DECK_SIZE.saturating_sub(p.revealed_cards.len()))
    } else {
        count
    };
    let mut pool: Vec<Card> = match belief {
        PublicBelief::Pool(by_class) => match by_class.get(&class_id) {
            Some(cards) if !cards.is_empty() => constructed::pool(cards, &p.revealed_cards, demand, rng),
            _ => constructed::pool(class_pool(class_id), &p.revealed_cards, demand, rng),
        },
        PublicBelief::Arch(by_class) => match by_class.get(&class_id) {
            Some(post) if !post.entries.is_empty() => post.sample_candidates(&revealed(w, opp), demand, rng),
            _ => constructed::pool(&belief.fallback_pool(class_id), &p.revealed_cards, demand, rng),
        },
    };
    if pool.len() < demand {
        pool = constructed::pool(&belief.fallback_pool(class_id), &p.revealed_cards, demand, rng);
    }
    if pool.len() < count {
        // Extra slots will receive their announced insertions or replacement
        // cards below. Keep any uncertain slots separate from the shuffled
        // library prefix, even when the public evidence is incomplete.
        let mut fill = rng.clone();
        let extras = count - pool.len();
        let mut seen = p.revealed_cards.to_vec();
        seen.extend_from_slice(&pool);
        let filler = constructed::pool(&belief.fallback_pool(class_id), &seen, extras, &mut fill);
        pool.extend_from_slice(&filler[..extras]);
    }
    pool
}

fn constraints<'a>(w: &'a Env, slots: &Slots, rng: &mut Rng) -> Vec<(usize, Requirement<'a>)> {
    let opp = slots.opp;
    let p = w.core.p(opp);
    let hidden = &slots.hidden;
    let n_hand = hidden.len();
    let mut needs = evidence::material_needs(p, &slots.hidden_mats, slots.materials_at);
    if n_hand > 0 && w.core.public_tutors.iter().any(|t| i64::from(t.owner) == opp) {
        let mut positions: Vec<_> = (0..n_hand).collect();
        rng.shuffle(&mut positions);
        let mut tutors: Vec<_> = w.core.public_tutors.iter().rev().filter(|t| i64::from(t.owner) == opp).collect();
        // A discount on "the card drawn" and its public search
        // predicate must describe the very same hypothetical card.
        positions.retain(|&k| {
            let h = &w.core.p(opp).hand[hidden[k]];
            let Some(source) = h.public_runtime.as_deref().and_then(|r| r.tutor_source) else { return true };
            if h.public_cost_modifiers().next().is_none() && h.public_runtime.as_ref().and_then(|r| r.deck_step).is_none() {
                return true;
            }
            let Some(cid) = bundle().card(source) else { return true };
            let token = cid.public_token();
            let step = h.public_runtime.as_deref().and_then(|r| r.deck_step).unwrap_or(0);
            let Some(i) = tutors.iter().position(|t| t.source_card == token && t.deck_step == step) else { return true };
            needs.push((k, Requirement::Draw(tutors.remove(i))));
            false
        });
        // A later ordinary draw cannot be the last matching card
        // searched before a miss. Preserve random order within the
        // same public deck prefix. If an exit erased the prefix,
        // only an unlabelled slot can represent that earlier draw.
        for tutor in tutors {
            let step = |&k: &usize| p.hand[hidden[k]].public_runtime.as_deref().and_then(|r| r.deck_step).unwrap_or(0);
            if let Some(i) = positions
                .iter()
                .position(|k| step(k) == tutor.deck_step)
                .or_else(|| positions.iter().position(|k| step(k) == 0))
            {
                needs.push((positions.remove(i), Requirement::Draw(tutor)));
            }
        }
    }
    needs
}

pub(super) fn draw(w: &mut Env, slots: &Slots, belief: &PublicBelief<'_>, rng: &mut Rng) -> Draws {
    let (opp, class_id, count) = (slots.opp, slots.class_id, slots.count);
    let hidden = &slots.hidden;
    let n_hand = hidden.len();
    let p = w.core.p(opp);
    let mut pool = prior(w, slots, belief, rng);
    let needs = constraints(w, slots, rng);
    if !needs.is_empty() {
        // Match draws from an altered deck against the actual transformed
        // entries below. A token or an off-class return is not evidence
        // for replacing a card in the original prior.
        let fixed: Vec<_> = needs
            .iter()
            .copied()
            .filter(|&(i, _)| i >= n_hand || p.hand[hidden[i]].public_runtime.as_ref().and_then(|r| r.deck_step).is_none())
            .collect();
        fit_evidence(&mut pool, &fixed, class_id, Some(&p.revealed_cards), belief.allowed_cards(class_id), rng);
    }
    let deal = if !w.core.p(opp).deck_changes.is_empty() {
        let evidence = deck::Evidence {
            hidden,
            count,
            banished: count - slots.banished_at,
            needs: &needs,
            allowed: belief.allowed_cards(class_id),
            hand_exits: &slots.hand_exits,
        };
        deck::sample(w.core.p(opp), evidence, &mut pool, rng)
    } else {
        deck::Deal::default()
    };
    let list = constructed::initial(w.core.p(opp), belief, n_hand, count, &pool, &deal, rng);
    w.core.deck_lists[opp as usize] = list.into();
    let mut mods = deal.mods;
    for m in mods.iter_mut().flatten() {
        for c in &mut m.cost_modifiers {
            c.modifier_id = w.core.allocate_modifier_id();
        }
        for s in &mut m.stat_modifiers {
            s.modifier_id = w.core.allocate_modifier_id();
        }
    }
    pool.truncate(count);
    Draws { pool, mods }
}
