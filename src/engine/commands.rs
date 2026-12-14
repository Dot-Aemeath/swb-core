//! The public command surface. A successful command includes the entire
//! settlement barrier, even for callers outside the policy environment.
//! Rule handlers are private to the engine and do not call this API.
use super::*;

impl Engine {
    /// Checked entry for a player command. A rejected command never pays
    /// resources, consumes a choice or advances the clock. An unexpected
    /// internal settlement error is fatal to this branch. Discard it.
    pub fn try_apply(&mut self, command: &Command) -> Result<(), EngineError> {
        self.resolve_command(command).map_err(|e| *e)
    }

    /// Alias of `try_apply`. Returns the same checked result.
    pub fn apply(&mut self, command: &Command) -> Result<(), EngineError> {
        self.try_apply(command)
    }

    fn resolve_command(&mut self, command: &Command) -> RuleResult {
        match (self.state.status(), command) {
            (MatchStatus::Finished { .. }, _) => return reject("The match has ended"),
            (MatchStatus::Choosing(req), Command::Choose { player_index, .. }) => {
                if *player_index != req.player_index {
                    return reject("Choice command belongs to the wrong player");
                }
            }
            (MatchStatus::Choosing(_), _) => return reject("A pending choice must be resolved first"),
            (MatchStatus::Main, Command::Choose { .. }) => return reject("There is no pending choice"),
            (MatchStatus::Main, _) => {
                if command.player_index() != self.current_player() {
                    return reject("Command belongs to the non-active player");
                }
            }
        };
        self.ensure_entity_ids()?;
        match command {
            Command::EndTurn { .. } => self.perform_end_turn()?,
            Command::PlayCard { hand_index, mode_id, .. } => self.perform_play_card(*hand_index, mode_id)?,
            Command::Attack { attacker_id, target_id, .. } => self.perform_attack(*attacker_id, *target_id)?,
            Command::Evolve { unit_id, .. } => self.perform_evolve_cmd(*unit_id, false)?,
            Command::SuperEvolve { unit_id, .. } => self.perform_evolve_cmd(*unit_id, true)?,
            Command::BeginFusion { fusion_entity_id, .. } => self.perform_begin_fusion(*fusion_entity_id)?,
            Command::ActivateAmulet { amulet_id, .. } => self.perform_activate_amulet(*amulet_id)?,
            Command::UseExtraPP { player_index } => self.perform_use_extra_pp(*player_index)?,
            Command::Choose { option_id, .. } => self.perform_choose(option_id)?,
        }
        self.finish_command().map_err(EngineError::settlement_error)?;
        Ok(())
    }

    pub(super) fn finish_command(&mut self) -> RuleResult {
        self.settle()?;
        self.resume_suspended_action()?;
        if self.suspended_attack().is_none() {
            self.resolution.active_super_evolution_attack = None;
        }
        self.prune_departed();
        self.state_version += 1;
        Ok(())
    }

    // Convenience methods must not bypass authorization or settlement.
    pub fn end_turn(&mut self) -> Result<(), EngineError> {
        self.apply(&Command::EndTurn { player_index: self.current_player() })
    }

    pub fn play_card(&mut self, hand_index: i64, mode_id: &str) -> Result<(), EngineError> {
        self.apply(&Command::PlayCard {
            player_index: self.current_player(),
            hand_index,
            mode_id: mode_id.to_owned().into(),
        })
    }

    pub fn attack(&mut self, attacker_id: i64, target_id: Option<i64>) -> Result<(), EngineError> {
        self.apply(&Command::Attack { player_index: self.current_player(), attacker_id, target_id })
    }

    pub fn evolve_cmd(&mut self, unit_id: i64, sup: bool) -> Result<(), EngineError> {
        let player_index = self.current_player();
        let command =
            if sup { Command::SuperEvolve { player_index, unit_id } } else { Command::Evolve { player_index, unit_id } };
        self.apply(&command)
    }

    pub fn begin_fusion(&mut self, fusion_entity_id: i64) -> Result<(), EngineError> {
        self.apply(&Command::BeginFusion { player_index: self.current_player(), fusion_entity_id })
    }

    pub fn activate_amulet(&mut self, amulet_id: i64) -> Result<(), EngineError> {
        self.apply(&Command::ActivateAmulet { player_index: self.current_player(), amulet_id })
    }

    pub fn use_extra_pp(&mut self, player_index: i64) -> Result<(), EngineError> {
        self.apply(&Command::UseExtraPP { player_index })
    }

    pub fn choose(&mut self, player_index: i64, option_id: &str) -> Result<(), EngineError> {
        self.apply(&Command::Choose { player_index, option_id: option_id.to_owned().into() })
    }

    /// Run opening effects for a fixture whose turn order has already
    /// been installed. Not a player command.
    pub fn start_scenario_turn(&mut self, owner: i64) -> Result<(), EngineError> {
        self.perform_start_turn(owner)?;
        self.finish_command().map_err(EngineError::settlement_error)?;
        Ok(())
    }
}
