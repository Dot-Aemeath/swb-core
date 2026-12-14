//! Options and previous picks visible to the chooser only.
use super::*;
use crate::obs::choice;
const _: () = assert!(V4_CHOICE_SLOTS == crate::env::MAX_CHOICE_OPTIONS);

impl View<'_> {
    pub(super) fn choices(&self, out: &mut [u8]) -> RuleResult {
        let Self { st, summary, graveyard_page, .. } = *self;
        if let Some(r) = summary.request {
            for (i, button) in choice::buttons(st, r, graveyard_page).enumerate() {
                let b = V4_CHOICE_OFF + i * V4_CHOICE_STRIDE;
                let (kind, slot) = if r.choice_kind == ChoiceKind::Graveyard && !matches!(button.kind, 2 | 3) {
                    (5, i as u8)
                } else if let (4, Some(slot)) = (button.kind, summary.fusion_slot) {
                    (4, slot as u8)
                } else {
                    (button.kind, button.slot)
                };
                out[b] = kind;
                out[b + 1] = slot;
                if let Some(c) = button.card {
                    put_u16(out, b + 2, card_token_v4_rule(c.definition())? as u32);
                }
                let cost = button.card.map_or(255, |c| c.cost());
                out[b + 4] = cost;
                let selected = r.selected_options.iter().any(|s| s.option_id == button.option.option_id);
                out[b + 5] = u8::from(selected)
                    | (u8::from(summary.confirm as usize == i + 1) << 1)
                    | (u8::from(summary.cancel as usize == i + 1) << 2)
                    | (u8::from(r.choice_kind == ChoiceKind::Mode) << 3)
                    | (u8::from(cost != 255) << 4);
            }
            // Prior picks are selected context after the g[67] buttons. They
            // have no corresponding legal action in the action metadata.
            for (i, (slot, card)) in (r.options.len()..V4_CHOICE_SLOTS).zip(choice::bound_board_choices(st, r)) {
                let b = V4_CHOICE_OFF + i * V4_CHOICE_STRIDE;
                out[b] = 1;
                out[b + 1] = slot;
                put_u16(out, b + 2, card_token_v4_rule(card.definition())? as u32);
                out[b + 4] = c8(card.effective_base_cost());
                out[b + 5] = 1 | (u8::from(out[b + 4] != 255) << 4);
            }
        }

        Ok(())
    }
}
