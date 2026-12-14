//! Action prices and flags. A prepared environment reuses the saved
//! decision. A raw engine streams the identical enumeration without a cache.
use super::*;
use crate::forms::PlayedForm;
use crate::types::PlayModeKind;

#[inline]
fn write(command: &Command, a: usize, player: &PlayerState, out: &mut [u8]) -> RuleResult {
    let (cost, flags) = match command {
        Command::PlayCard { hand_index, mode_id, .. } => {
            let c = player
                .hand
                .get(*hand_index as usize)
                .ok_or_else(|| EngineError::internal_box("Cached action references an absent hand slot"))?;
            let form = PlayedForm::resolve(c.definition, mode_id)
                .ok_or_else(|| EngineError::internal_box("Invalid play mode in cached action"))?;
            let flags = match form.kind() {
                None => 0,
                Some(PlayModeKind::Enhance) => ACT_FLAG_ENHANCE,
                Some(PlayModeKind::Accelerate) => ACT_FLAG_ACCELERATE,
                Some(PlayModeKind::Crystallize) => ACT_FLAG_CRYSTALLIZE,
            };
            (form.mode().map_or_else(|| c.current_cost(), |m| m.cost), flags)
        }
        Command::BeginFusion { .. } => (0, ACT_FLAG_FUSION),
        Command::ActivateAmulet { amulet_id, .. } => {
            let price = player
                .board
                .iter()
                .find(|x| x.entity_id() == *amulet_id)
                .and_then(|x| bundle().activation_for(x.definition().card_id))
                .ok_or_else(|| EngineError::internal_box("Missing activation in cached action"))?
                .cost;
            (price, ACT_FLAG_ACTIVATE)
        }
        Command::UseExtraPP { .. } => (0, ACT_FLAG_USES_EXTRA_PP),
        Command::EndTurn { .. }
        | Command::Attack { .. }
        | Command::Evolve { .. }
        | Command::SuperEvolve { .. }
        | Command::Choose { .. } => return Ok(()),
    };
    let extra = player.extra_pp_pending
        && cost >= player.mana
        && matches!(command, Command::PlayCard { .. } | Command::ActivateAmulet { .. });
    if a >= V4_ACTIONS_SLOTS {
        return Err(EngineError::internal_box("Action exceeds V4 metadata slots"));
    }
    out[2 * a] = c8(cost);
    out[2 * a + 1] = flags | if extra { ACT_FLAG_USES_EXTRA_PP } else { 0 };
    Ok(())
}

pub(super) fn encode(
    e: &Engine,
    prepared: Option<&Env>,
    perspective: i64,
    unknown: &ObsV4Unknown,
    out: &mut [u8],
) -> RuleResult {
    let out = &mut out[V4_ACTIONS_OFF..V4_ACTIONS_OFF + V4_ACTIONS_SLOTS * V4_ACTIONS_STRIDE];
    if e.current_player() == perspective && !e.terminated() && e.state.pending_choice().is_none() {
        let player = e.p(perspective);
        match prepared {
            Some(env) if !env.truncated => {
                for (a, c) in env.encoded_commands() {
                    write(c, a, player, out)?;
                }
            }
            Some(_) => {}
            None => {
                let mut result = Ok(());
                Env::enumerate(e, 0, |a, c| {
                    if let Some(a) = a.filter(|_| result.is_ok()) {
                        result = write(&c, a, player, out);
                    }
                })?;
                result?;
            }
        }
    }
    // Apply only explicitly requested overlays, even on absent slots.
    for (a, &flags) in unknown.action_unknown.iter().enumerate() {
        if flags & UNK_ACTION_UNVERIFIED != 0 {
            out[2 * a + 1] |= ACT_FLAG_UNVERIFIED;
        }
        if flags & UNK_ACTION_COST != 0 {
            out[2 * a] = 255;
            out[2 * a + 1] |= ACT_FLAG_COST_UNKNOWN;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::load_bundle;
    use crate::state::HandCard;

    #[test]
    fn inconsistent_cached_commands_return_an_error_before_writing() {
        let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let mut p = PlayerState::new(vec![], 2, "test".into());
        p.hand.push(HandCard::new(b.card(10001110).unwrap(), 1));
        let mut out = [234; V4_ACTIONS_SLOTS * V4_ACTIONS_STRIDE];
        for (a, cmd) in [
            (3, Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "missing".into() }),
            (3, Command::PlayCard { player_index: 0, hand_index: -1, mode_id: "".into() }),
            (3, Command::ActivateAmulet { player_index: 0, amulet_id: -1 }),
            (usize::MAX, Command::UseExtraPP { player_index: 0 }),
        ] {
            assert!(matches!(write(&cmd, a, &p, &mut out).map_err(|e| *e), Err(EngineError::Internal(_))));
        }
        assert!(out.iter().all(|&v| v == 234));
    }
}
