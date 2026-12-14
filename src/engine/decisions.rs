//! Enumerate legal commands in rule order. The environment chooses how to
//! number these symbolic positions. No engine rule depends on action offsets.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    End,
    Extra,
    Play(usize),
    Special { hand: usize, slot: usize },
    Attack { attacker: usize, target: Option<usize> },
    EvolveOrActivate(usize),
    SuperEvolve(usize),
    Choose(usize),
}

impl Engine {
    pub fn legal_commands(&mut self) -> RuleResult<Vec<Command>> {
        self.ensure_entity_ids()?;
        let mut commands = Vec::new();
        self.visit_legal(|_, command| commands.push(command));
        Ok(commands)
    }

    /// Requires stable entity ids. A read-only search node already has them.
    pub(crate) fn visit_legal(&self, emit: impl FnMut(Position, Command)) {
        self.visit_legal_with_enhance(None, emit);
    }

    pub(crate) fn visit_legal_with_enhance(
        &self,
        mut enhance_mask: Option<&mut u16>,
        mut emit: impl FnMut(Position, Command),
    ) {
        if self.terminated() {
            return;
        }
        if let Some(req) = self.state.pending_choice() {
            // The original index is a bit mask for mulligan, including
            // holes when the number of remaining cards limits replacements.
            let exchanging = req.continuation_id == ChoiceOrigin::Mulligan;
            for (i, option) in req.options.iter().enumerate() {
                if !exchanging || self.mulligan_available(req.player_index, i) {
                    emit(
                        Position::Choose(i),
                        Command::Choose { player_index: req.player_index, option_id: option.option_id.clone() },
                    );
                }
            }
            return;
        }
        let cp = self.current_player();
        let player = self.p(cp);
        emit(Position::End, Command::EndTurn { player_index: cp });
        if self.can_use_extra_pp(cp) {
            emit(Position::Extra, Command::UseExtraPP { player_index: cp });
        }
        for (i, hand) in player.hand.iter().take(self.cfg.max_hand).enumerate() {
            let mut slot = 0;
            if self.can_begin_fusion(cp, i) {
                emit(
                    Position::Special { hand: i, slot },
                    Command::BeginFusion { player_index: cp, fusion_entity_id: hand.entity_id },
                );
                slot += 1;
            }
            let Some(options) = self.play_options(cp, i) else {
                if let Some(em) = enhance_mask.as_deref_mut() {
                    if i < MAX_HAND && self.selected_enhance_mode(cp, i).is_some() {
                        *em |= 1u16 << i;
                    }
                }
                continue;
            };
            if let Some(em) = enhance_mask.as_deref_mut() {
                if i < MAX_HAND && options.has_selected_enhance() {
                    *em |= 1u16 << i;
                }
            }
            let play = |mode_id| Command::PlayCard { player_index: cp, hand_index: i as i64, mode_id };
            if options.quote(None).is_some() {
                emit(Position::Play(i), play("normal".into()));
            }
            for mode in hand.definition.modes() {
                if options.quote(Some(mode)).is_some() {
                    emit(Position::Special { hand: i, slot }, play(mode.mode_id.clone()));
                    slot += 1;
                }
            }
        }
        if let Some(em) = enhance_mask {
            if self.cfg.max_hand < MAX_HAND {
                for i in self.cfg.max_hand..player.hand.len().min(MAX_HAND) {
                    if self.selected_enhance_mode(cp, i).is_some() {
                        *em |= 1u16 << i;
                    }
                }
            }
        }
        for (i, e) in player.board.iter().enumerate() {
            if let BoardCard::Amulet(a) = e {
                if self.amulet_available(a, cp) {
                    emit(
                        Position::EvolveOrActivate(i),
                        Command::ActivateAmulet { player_index: cp, amulet_id: a.entity_id },
                    );
                }
            }
        }
        let can_evolve = self.evolution_payment(cp, false).is_ok();
        let can_super = self.evolution_payment(cp, true).is_ok();
        if can_evolve || can_super {
            for (i, e) in player.board.iter().enumerate() {
                if let BoardCard::Unit(u) = e {
                    if !u.evolved {
                        if can_evolve {
                            emit(Position::EvolveOrActivate(i), Command::Evolve { player_index: cp, unit_id: u.entity_id });
                        }
                        if can_super {
                            emit(Position::SuperEvolve(i), Command::SuperEvolve { player_index: cp, unit_id: u.entity_id });
                        }
                    }
                }
            }
        }
        let opponent = self.p(1 - cp);
        let mut guard = None;
        for (i, e) in player.board.iter().enumerate() {
            let Some(u) = e.as_unit() else { continue };
            if !Self::can_declare_attack(player, u) {
                continue;
            }
            let targets = self.attack_targets(u, *guard.get_or_insert_with(|| Self::has_available_guard(opponent)));
            let attack = |target_id| Command::Attack { player_index: cp, attacker_id: u.entity_id, target_id };
            if targets.leader() {
                emit(Position::Attack { attacker: i, target: None }, attack(None));
            }
            for (j, t) in opponent.board.iter().enumerate() {
                let Some(t) = t.as_unit() else { continue };
                if targets.follower(t).is_ok() {
                    emit(Position::Attack { attacker: i, target: Some(j) }, attack(Some(t.entity_id)));
                }
            }
        }
    }
}
