//! Choice information visible to a single player. Lookup is restricted
//! to public board objects and the chooser's own private zones. All
//! observation formats use the same button identities and prior picks.
use super::*;
use crate::bundle::Card;
use crate::env::{GRAVEYARD_PAGE_SIZE, MAX_CHOICE_OPTIONS};
const _: () = assert!(MAX_CHOICE_OPTIONS == 16 && GRAVEYARD_PAGE_SIZE == MAX_CHOICE_OPTIONS);

#[derive(Clone, Copy, Default)]
pub(crate) struct Summary<'a> {
    pub request: Option<&'a ChoiceRequest>,
    pub source: Option<Card>,
    pub fusion_slot: Option<usize>,
    pub flags: u8,
    pub depth: u8,
    pub confirm: u8,
    pub cancel: u8,
}

#[derive(Clone, Copy)]
pub(crate) enum VisibleCard<'a> {
    Hand(&'a HandCard),
    Board(&'a BoardCard),
    Grave(Card),
}
impl VisibleCard<'_> {
    pub fn definition(self) -> Card {
        match self {
            Self::Hand(h) => h.definition,
            Self::Board(b) => b.definition(),
            Self::Grave(c) => c,
        }
    }
    pub fn cost(self) -> u8 {
        c8(match self {
            Self::Hand(h) => h.current_cost(),
            Self::Board(b) => b.effective_base_cost(),
            Self::Grave(c) => c.cost,
        })
    }
}

pub(crate) struct Button<'a> {
    pub kind: u8,
    pub slot: u8,
    pub card: Option<VisibleCard<'a>>,
    pub option: &'a ChoiceOption,
}

impl<'a> Summary<'a> {
    #[inline]
    pub fn new(st: &'a GameState, viewer: i64) -> Self {
        let depth = c8(st.effect_stack.len() as i64);
        let Some(req) = st.pending_choice() else { return Self { depth, ..Default::default() } };
        if req.player_index != viewer {
            return Self::default();
        }
        let me = &st.players[viewer as usize];
        let fusion_slot = req.fusion_source_slot(&me.hand);
        let source = st
            .effect_stack
            .last()
            .map(|f| f.source_card)
            .or_else(|| fusion_slot.and_then(|slot| me.hand.get(slot)).map(|h| h.definition));
        let mut confirm = 0;
        let mut cancel = 0;
        for (i, o) in req.options.iter().take(MAX_CHOICE_OPTIONS).enumerate() {
            match o.option_id.as_str() {
                "fusion:confirm" | "optional:yes" => confirm = (i + 1) as u8,
                "fusion:cancel" | "optional:no" => cancel = (i + 1) as u8,
                _ => {}
            }
        }
        let flags = u8::from(req.continuation_id == ChoiceOrigin::Mulligan)
            | match req.choice_kind {
                ChoiceKind::Fusion => 1 << 1,
                ChoiceKind::Mode => 1 << 2,
                ChoiceKind::Hand => 1 << 3,
                ChoiceKind::Board => 1 << 4,
                ChoiceKind::Graveyard => 1 << 5,
                ChoiceKind::Confirm => 1 << 6,
                ChoiceKind::Generic => 0,
            }
            | (u8::from(req.allow_duplicate_targets) << 7);
        Self { request: Some(req), source, fusion_slot, flags, depth, confirm, cancel }
    }
}

fn visible<'a>(me: &'a PlayerState, other: &'a PlayerState, id: i64) -> Option<(u8, VisibleCard<'a>)> {
    if let Some((i, c)) = me.hand.iter().enumerate().find(|(_, h)| h.entity_id == id) {
        return Some((i as u8, VisibleCard::Hand(c)));
    }
    for (side, p) in [me, other].into_iter().enumerate() {
        if let Some((i, b)) = p.board.iter().enumerate().find(|(_, b)| b.entity_id() == id) {
            return Some(((side * MAX_BOARD + i) as u8, VisibleCard::Board(b)));
        }
    }
    me.graveyard.iter().find(|g| g.entity_id == id).map(|c| (255, VisibleCard::Grave(c.definition)))
}

/// The legacy format assigns graveyard entities to the board kind with
/// unknown slot. V4 distinguishes the local page slot in its writer.
pub(crate) fn buttons<'a>(st: &'a GameState, req: &'a ChoiceRequest, page: usize) -> impl Iterator<Item = Button<'a>> {
    let viewer = req.player_index;
    let me = &st.players[viewer as usize];
    let other = &st.players[(1 - viewer) as usize];
    let offset = if req.choice_kind == ChoiceKind::Graveyard { page.saturating_mul(GRAVEYARD_PAGE_SIZE) } else { 0 };
    req.options.iter().skip(offset).take(MAX_CHOICE_OPTIONS).enumerate().map(move |(i, o)| {
        let item = o.entity_id.and_then(|id| visible(me, other, id));
        let (kind, slot) = if let Some(p) = o.leader_player_index {
            (3, u8::from(p != viewer))
        } else if o.option_id.starts_with("hand:") {
            (
                2,
                match item {
                    Some((slot, VisibleCard::Hand(_))) => slot,
                    _ => 255,
                },
            )
        } else if o.entity_id.is_some() {
            (
                1,
                match item {
                    Some((slot, VisibleCard::Board(_))) => slot,
                    _ => 255,
                },
            )
        } else {
            (4, req.mode_slot(st, o, i))
        };
        Button { kind, slot, card: item.map(|(_, card)| card), option: o }
    })
}

/// Earlier manual picks still used by this effect, e.g. the ally in
/// 10151310 while choosing the enemy. Only the decider's current frame
/// may contribute, and only objects still visible on the board.
pub(crate) fn bound_board_choices<'a>(st: &'a GameState, req: &ChoiceRequest) -> impl Iterator<Item = (u8, &'a BoardCard)> {
    use crate::types::{EffectKind, TargetKind};
    let pi = req.player_index as usize;
    let frame = st.effect_stack.last().filter(|f| req.choice_kind == ChoiceKind::Board && f.controller == req.player_index);
    frame.into_iter().flat_map(move |f| {
        [pi, 1 - pi].into_iter().enumerate().flat_map(move |(side, owner)| {
            st.players[owner].board.iter().enumerate().filter_map(move |(slot, card)| {
                let chosen = f.target_bindings.iter().any(|binding| {
                    let (key, op) = (&binding.key, &binding.operation);
                    op.kind == EffectKind::SelectTargets
                        && crate::targeting::is_manual_target(op.target)
                        && binding.snapshots.iter().any(|s| {
                            s.entity_id == card.entity_id() && s.board_object.as_ref().is_some_and(|o| o.oid == card.oid())
                        })
                        && f.operations
                            .iter()
                            .skip(f.next_index as usize)
                            .any(|next| next.target == TargetKind::PreviousTarget && next.target_key.as_ref() == Some(key))
                });
                chosen.then_some(((side * 5 + slot) as u8, card))
            })
        })
    })
}
