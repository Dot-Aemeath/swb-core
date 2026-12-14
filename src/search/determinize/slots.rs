//! Map public observations onto the positions which require a draw.
//! Linked hand slots and copied sacrifices must not spend a second draw.
use super::*;
use redraw::{place_anonymous_transform, redraw_known, sample_hand_positions};

pub(super) enum LinkedCard {
    Shown(Card),
    Peer(usize),
}

/// Sample one possible order after a copy has lost its public slot.
/// Charge the pool once per pair, or zero times for a pair whose other
/// member was already counted in the visible evidence.
fn link_hand(
    p: &PlayerState,
    hidden: &mut Vec<usize>,
    exits: &mut Vec<HandLink>,
    tutors: &[PublicTutorConstraint],
    owner: i64,
    rng: &mut Rng,
) -> Vec<(usize, LinkedCard)> {
    let mut options: Vec<_> = p.hand_links.iter().collect();
    // A public tutor that cannot hit any card in the original class can
    // force the identity of a private return, e.g. a returned Knight.
    for t in tutors.iter().filter(|t| t.owner as i64 == owner) {
        if bundle()
            .cards
            .iter()
            .any(|c| c.is_collectible && (c.class_id == 0 || c.class_id == p.class_id) && t.matches_definition(c))
        {
            continue;
        }
        let fits = |row: &&Vec<HandLink>| {
            row.iter().any(|cell| matches!(cell,
            HandLink::Returned(step, Some(id)) if *step < t.deck_step && bundle().card(*id).is_some_and(|c| t.matches_definition(c))))
        };
        if options.iter().any(fits) {
            options.retain(fits);
        }
    }
    let (row, tail) = HandLink::split(options[rng.below(options.len())]);
    let mut linked = Vec::new();
    if row.len() <= hidden.len() {
        exits.extend_from_slice(tail);
        for (j, &cell) in row.iter().enumerate() {
            let source = match cell {
                HandLink::Shown(id) => bundle().card(id).map(LinkedCard::Shown),
                HandLink::Pair(_) => row[..j].iter().position(|&v| v == cell).map(|k| LinkedCard::Peer(hidden[k])),
                HandLink::Unpaired | HandLink::Returned(..) | HandLink::Banished(_) | HandLink::Fused(..) => None,
            };
            if let Some(source) = source {
                linked.push((hidden[j], source));
            }
        }
        hidden.retain(|i| !linked.iter().any(|(j, _)| j == i));
    }
    linked
}

/// One contiguous sample contains the hand, deck, fusion materials,
/// overdraws and concealed banishes in that order. Offsets are computed
/// only here so a new zone cannot silently shift one consumer.
pub(super) struct Slots {
    pub opp: i64,
    pub class_id: i64,
    pub hidden: Vec<usize>,
    pub private_copies: Vec<usize>,
    pub hidden_mats: Vec<usize>,
    pub private_mats: Vec<usize>,
    pub hand_exits: Vec<HandLink>,
    pub linked_slots: Vec<(usize, LinkedCard)>,
    pub linked_materials: Vec<(usize, Card)>,
    pub burns: Vec<usize>,
    pub generated_burns: Vec<usize>,
    pub banished: Vec<Card>,
    pub deck_at: usize,
    pub materials_at: usize,
    pub burns_at: usize,
    pub banished_at: usize,
    pub count: usize,
}

impl Slots {
    pub fn collect(w: &mut Env, opp: i64, belief: &PublicBelief<'_>, rng: &mut Rng) -> Result<Self, EngineError> {
        let (mut hidden, private_copies, mut hidden_mats, mut private_mats) = {
            if w.core.p(opp).hand_span.is_some() {
                sample_hand_positions(w.core.pm(opp), rng)?;
            }
            place_anonymous_transform(&mut w.core.pm(opp).hand, rng);
            for h in &mut w.core.pm(opp).hand {
                if h.public_known {
                    redraw_known(h, rng);
                }
            }
            let p = w.core.p(opp);
            // Unlike the oracle, a public prior cannot use the real origin to
            // distinguish a draw from a copy whose tracking became ambiguous.
            let (hidden, copies): (Vec<_>, Vec<_>) =
                (0..p.hand.len()).filter(|&i| !p.hand[i].public_known).partition(|&i| p.hand[i].copy_source.is_none());
            let (materials, private): (Vec<_>, Vec<_>) =
                (0..p.fusion_materials.len()).filter(|&i| !p.fusion_materials[i].public_known).partition(|&i| {
                    let m = &p.fusion_materials[i];
                    // A copied subject can require a class or tribe that
                    // cannot occur in the owner's initial deck. Use only
                    // the public filter and the format to decide this.
                    m.copy_source.is_none()
                        && bundle().fusion_for(m.fused_into_card_id).is_none_or(|d| {
                            let possible = |c: Card| {
                                c.is_collectible
                                    && (c.class_id == 0 || c.class_id == p.class_id)
                                    && deck_filter_matches(&d.material_filter, c)
                            };
                            match belief.allowed_cards(p.class_id) {
                                Some(cards) => cards.iter().copied().any(possible),
                                None => bundle().cards.iter().any(possible),
                            }
                        })
                });
            (hidden, copies, materials, private)
        };
        let mut hand_exits = Vec::new();
        // A link row covers a prefix of the face-down hand. New copies
        // appended after that prefix do not erase its joint constraints.
        // A transform inside the prefix would invalidate the slot mapping.
        let prefix_unchanged = |p: &PlayerState| {
            p.hand_links.first().is_some_and(|row| {
                let width = HandLink::split(row).0.len();
                p.hand.iter().filter(|h| !h.public_known).take(width).all(|h| h.copy_source.is_none())
            })
        };
        let mut linked_slots = if prefix_unchanged(w.core.p(opp))
            && (!w.core.public_tutors.iter().any(|t| t.owner as i64 == opp)
                || w.core.p(opp).hand_links[0].iter().any(HandLink::is_exit))
        {
            link_hand(w.core.p(opp), &mut hidden, &mut hand_exits, &w.core.public_tutors, opp, rng)
        } else {
            vec![]
        };
        let hand = &w.core.p(opp).hand;
        for &changed in &private_copies {
            let Some(s) = hand[changed].copy_source.as_deref().filter(|s| !s.known_before.is_empty()) else { continue };
            for &(rank, id) in &s.known_before {
                if let Some((i, _)) = hand.iter().enumerate().filter(|(_, h)| !h.public_known).nth(rank) {
                    // Only the sampled position lost its former identity.
                    // A surviving token does not consume an original draw.
                    if hidden.contains(&i) {
                        linked_slots.push((
                            i,
                            LinkedCard::Shown(
                                bundle()
                                    .card(id)
                                    .ok_or_else(|| EngineError::Internal("Invalid revealed copy source".into()))?,
                            ),
                        ));
                        hidden.retain(|&k| k != i);
                    }
                }
            }
        }
        // A public grant can be the sacrifice or a surviving hand card, but
        // cannot supply both. A linked grant does not use a deck draw.
        let mut linked_materials = Vec::new();
        for exit in &hand_exits {
            if let HandLink::Fused(sequence, Some(id)) = exit {
                if let Some(i) = w.core.p(opp).fusion_materials.iter().position(|m| m.consumed_sequence == *sequence) {
                    linked_materials.push((
                        i,
                        bundle().card(*id).ok_or_else(|| EngineError::Internal("Invalid revealed material".into()))?,
                    ));
                    if let Some(j) = hidden_mats.iter().position(|&k| k == i) {
                        hidden_mats.remove(j);
                        private_mats.push(i);
                    }
                }
            }
        }
        if !linked_materials.is_empty() {
            private_mats.sort_unstable();
        }
        // Both kinds of burn conceal their identity, but only an overdraw
        // consumes a card from the deck. Copies and generated cards that
        // missed the hand limit have their own (possibly unknown) source.
        let (burns, generated_burns): (Vec<_>, Vec<_>) = w
            .core
            .p(opp)
            .graveyard
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.identity_public())
            .map(|(i, _)| i)
            .partition(|&i| w.core.p(opp).graveyard[i].entry_cause == "overdraw");
        let mut banished = vec![];
        if !w.core.p(opp).banished.is_empty() {
            banished.extend(
                w.core
                    .public_banished
                    .iter()
                    .filter(|r| r.owner as i64 == opp && r.flags & 1 != 0)
                    .map(|r| &bundle().cards[r.card as usize - 2]),
            );
        }
        for exit in &hand_exits {
            if let HandLink::Banished(Some(id)) = exit {
                if banished.len() < w.core.p(opp).banished.len() {
                    banished.extend(bundle().card(*id));
                }
            }
        }
        let n_private_banish = w.core.p(opp).banished.len().saturating_sub(banished.len());
        let deck_at = hidden.len();
        let materials_at = deck_at + w.core.p(opp).deck.len();
        let burns_at = materials_at + hidden_mats.len();
        let banished_at = burns_at + burns.len();
        let count = banished_at + n_private_banish;
        Ok(Self {
            opp,
            class_id: w.core.player_classes[opp as usize],
            hidden,
            private_copies,
            hidden_mats,
            private_mats,
            hand_exits,
            linked_slots,
            linked_materials,
            burns,
            generated_burns,
            banished,
            deck_at,
            materials_at,
            burns_at,
            banished_at,
            count,
        })
    }
}
