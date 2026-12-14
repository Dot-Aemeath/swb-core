//! Restore leader-area triggers before resolving damage sources on the two complete boards.
use super::*;
fn restore_faith_abilities(def: &FaithDefinition, grants: &[String]) -> Result<Vec<FaithGrantedAbility>, String> {
    let mut abilities = Vec::with_capacity(grants.len());
    for id in grants {
        // In this ruleset a faith's source card grants abilities in the
        // operations that run after paying its faith cost.
        let grant = Trigger::ALL
            .iter()
            .flat_map(|&t| bundle().operations_for(def.source_card_id, t).iter())
            .flat_map(|op| op.faith_operations.iter())
            .find(|op| {
                op.kind == EffectKind::GrantFaithAbility
                    && op.faith_id.as_ref() == Some(&def.faith_id)
                    && op.faith_ability_id.as_deref() == Some(id.as_str())
            })
            .ok_or_else(|| format!("unknown ability {id} for faith {}", def.faith_id))?;
        let trigger = grant
            .faith_trigger
            .as_deref()
            .and_then(FaithTrigger::from_str_opt)
            .ok_or_else(|| format!("missing trigger for {id}"))?;
        abilities.push(FaithGrantedAbility {
            ability_id: Str::owned(id),
            trigger,
            operations: grant.faith_operations.clone(),
            granted_sequence: abilities.len() as i64 + 1,
        });
    }
    Ok(abilities)
}

pub(super) fn leader_area(
    env: &mut Env,
    pi: i64,
    s: &LiveSide,
) -> Result<(Vec<EmblemInstance>, Vec<FaithInstance>), String> {
    let mut emblems = Vec::new();
    for (index, item) in s.emblems.iter().enumerate() {
        let definition = *bundle().emblem_def(&item.id).ok_or_else(|| format!("unknown emblem {}", item.id))?;
        let entity_id = env.core.state.allocate_entity_id();
        restore_listeners(
            &mut env.core.state,
            entity_id,
            definition.source_card_id,
            ListenerZone::LeaderArea,
            &item.listeners,
        )?;
        emblems.push(EmblemInstance {
            emblem_id: definition.emblem_id.clone(),
            definition,
            entity_id,
            controller: pi,
            created_sequence: index as i64 + 1,
            countdown: item.countdown,
            countdown_before: item.countdown_before.or(item.countdown),
            activation_counts: item.activation_counts.clone(),
            random_choice_history: restore_choices(&item.random_choice_history),
            once_per_turn_used: item.once_per_turn_used.clone(),
        });
    }
    let mut faiths = Vec::new();
    for (index, item) in s.faiths.iter().enumerate() {
        let definition = *bundle()
            .faith_defs
            .values()
            .find(|f| f.faith_id.as_str() == item.id)
            .ok_or_else(|| format!("unknown faith {}", item.id))?;
        let granted_abilities = restore_faith_abilities(definition, &item.granted_abilities)?;
        faiths.push(FaithInstance {
            definition,
            entity_id: env.core.state.allocate_entity_id(),
            controller: pi,
            created_sequence: index as i64 + 1,
            value: item.value,
            next_granted_ability_sequence: granted_abilities.len() as i64 + 1,
            granted_abilities,
            mode_selection_bonus: item.mode_selection_bonus,
        });
    }
    Ok((emblems, faiths))
}
pub(super) fn restore_leader_damage(env: &mut Env, pi: i64, side: &LiveSide) -> Result<(), String> {
    let mut mods = Vec::with_capacity(side.leader_damage_modifiers.len());
    for m in &side.leader_damage_modifiers {
        let (source_controller, source_entity_id, source_card_id) = match (&m.value.source, m.lifetime.duration()) {
            (Some(src), ModifierDuration::WhileSourceInPlay) if matches!(src.side, 0 | 1) => {
                let card = env
                    .core
                    .p(src.side)
                    .board
                    .get(src.slot)
                    .filter(|obj| obj.definition().card_id == src.card)
                    .ok_or("leader modifier source does not match board")?;
                (Some(src.side), Some(card.entity_id()), Some(src.card))
            }
            (None, ModifierDuration::WhileSourceInPlay) => return Err("missing leader modifier source".into()),
            (None, _) => (None, None, None),
            _ => return Err("invalid leader modifier source".into()),
        };
        mods.push(LeaderDamageModifier {
            modifier_id: env.core.allocate_modifier_id(),
            mode: m.value.mode,
            amount: m.value.amount,
            lifetime: m.lifetime,
            source_controller,
            source_entity_id,
            source_card_id,
        });
    }
    env.core.pm(pi).leader_damage_modifiers = mods;
    Ok(())
}
