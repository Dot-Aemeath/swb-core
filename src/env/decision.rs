//! Convert engine positions to policy offsets in one place. The mask,
//! executable command and V4 metadata share the exact same enumeration.
use super::*;
use crate::engine::decisions::Position;
use crate::error::RuleResult;

pub(super) enum Selection {
    Page(usize),
    Execute(Command),
}

const NOT_ENCODED: u8 = u8::MAX;
const _: () = assert!(ACTION_SIZE < NOT_ENCODED as usize);

fn encode(position: Position) -> Option<usize> {
    let action = match position {
        Position::End => END_TURN,
        Position::Extra => USE_EXTRA_PP,
        Position::Play(i) if i >= MAX_HAND => return None,
        Position::EvolveOrActivate(i) | Position::SuperEvolve(i) if i >= MAX_BOARD => return None,
        Position::Attack { attacker, target } if attacker >= MAX_BOARD || target.is_some_and(|i| i >= MAX_BOARD) => {
            return None
        }
        Position::Play(i) => PLAY_OFFSET + i,
        Position::EvolveOrActivate(i) => EVOLVE_OFFSET + i,
        Position::SuperEvolve(i) => SUPER_EVOLVE_OFFSET + i,
        Position::Attack { attacker, target } => {
            ATTACK_OFFSET + attacker * TARGETS_PER_ATTACKER + target.map_or(0, |i| i + 1)
        }
        Position::Special { hand, slot } => {
            if hand >= MAX_HAND || slot >= MAX_SPECIAL_MODES {
                return None;
            }
            MODE_PLAY_OFFSET + hand * MAX_SPECIAL_MODES + slot
        }
        Position::Choose(i) => {
            if i >= MAX_CHOICE_OPTIONS {
                return None;
            }
            CHOICE_OFFSET + i
        }
    };
    Some(action)
}

/// Storage is local to an environment and reused across steps and resets.
/// Search clones intentionally start empty. Commands remain in engine order.
pub(super) struct Decision {
    stamp: Option<(i64, usize, bool)>,
    mask: Mask,
    /// Direct O(1) action -> index into `commands` (`NOT_ENCODED` if absent).
    cmd_slot: [u8; ACTION_SIZE],
    enhance_mask: Option<u16>,
    commands: Vec<Command>,
    indices: Vec<u8>,
}

impl Decision {
    pub(super) fn new() -> Self {
        Self {
            stamp: None,
            mask: [false; ACTION_SIZE],
            cmd_slot: [NOT_ENCODED; ACTION_SIZE],
            enhance_mask: None,
            commands: Vec::new(),
            indices: Vec::new(),
        }
    }

    #[inline]
    fn lookup(&self, action: usize) -> Option<&Command> {
        let idx = *self.cmd_slot.get(action)?;
        if idx == NOT_ENCODED {
            None
        } else {
            self.commands.get(idx as usize)
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.stamp = None;
        self.enhance_mask = None;
        for &a in &self.indices {
            if (a as usize) < ACTION_SIZE {
                self.cmd_slot[a as usize] = NOT_ENCODED;
            }
        }
        self.commands.clear();
        self.indices.clear();
    }
}

impl Env {
    /// For scenario editors mutating fields directly. Engine::apply and
    /// Env::step already invalidate a cached decision via the version.
    pub fn invalidate_decision(&mut self) {
        self.decision.invalidate();
        self.core.invalidate_entity_ids();
        self.decision_id.take();
        self.previous_decision = None;
    }

    // The rule kernel permits custom capacities. The action ABI has fixed partitions.
    #[inline]
    pub(super) fn validate_config(cfg: &GameConfig) -> RuleResult {
        if cfg.max_hand > MAX_HAND || cfg.max_board > MAX_BOARD {
            return Err(EngineError::illegal_box("action-112-v2 supports at most 9 hand and 5 board slots"));
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn validate_action_space(core: &Engine) -> RuleResult {
        Self::validate_config(&core.cfg)?;
        if core.state.players.iter().any(|p| p.hand.len() > MAX_HAND || p.board.len() > MAX_BOARD) {
            return Err(EngineError::internal_box("Position exceeds action-112-v2 hand or board capacity"));
        }
        Ok(())
    }

    fn prepare_decision(&mut self) -> RuleResult {
        Self::validate_action_space(&self.core)?;
        self.sync_choice_page();
        let stamp = (self.core.state_version(), self.graveyard_page, self.truncated);
        let cache = &mut self.decision;
        if cache.stamp == Some(stamp) {
            return Ok(());
        }
        cache.invalidate();
        cache.mask.fill(false);
        if !self.truncated && !self.core.terminated() {
            self.core.ensure_entity_ids()?;
            if matches!(self.core.state.pending_choice(), Some(r) if r.choice_kind == ChoiceKind::Graveyard) {
                Self::fill_grave_page_mask(&self.core, self.graveyard_page, &mut cache.mask);
            } else {
                let mut em = 0u16;
                let track_enhance = self.core.state.pending_choice().is_none();
                self.core.visit_legal_with_enhance(track_enhance.then_some(&mut em), |position, command| {
                    let action = encode(position);
                    let pos = cache.commands.len();
                    if let Some(i) = action {
                        cache.mask[i] = true;
                        if cache.cmd_slot[i] == NOT_ENCODED && pos < NOT_ENCODED as usize {
                            cache.cmd_slot[i] = pos as u8;
                        }
                    }
                    cache.indices.push(action.map_or(NOT_ENCODED, |a| a as u8));
                    cache.commands.push(command);
                });
                if track_enhance {
                    cache.enhance_mask = Some(em);
                }
            }
        }
        cache.stamp = Some(stamp);
        Ok(())
    }

    pub(crate) fn enumerate(
        core: &Engine,
        page: usize,
        mut record: impl FnMut(Option<usize>, Command),
    ) -> RuleResult<Mask> {
        Self::validate_action_space(core)?;
        let mut mask = [false; ACTION_SIZE];
        if core.terminated() {
            return Ok(mask);
        }
        if matches!(core.state.pending_choice(), Some(r) if r.choice_kind == ChoiceKind::Graveyard) {
            Self::fill_grave_page_mask(core, page, &mut mask);
            return Ok(mask);
        }
        core.visit_legal(|position, command| {
            let action = encode(position);
            if let Some(i) = action {
                mask[i] = true;
            }
            record(action, command);
        });
        Ok(mask)
    }

    fn fill_grave_page_mask(core: &Engine, page: usize, m: &mut Mask) {
        let req = match core.state.pending_choice() {
            Some(r) if r.choice_kind == ChoiceKind::Graveyard => r,
            _ => return,
        };
        let total = req.options.len();
        let start = page.saturating_mul(GRAVEYARD_PAGE_SIZE);
        let end = start.saturating_add(GRAVEYARD_PAGE_SIZE).min(total);
        for i in start..end {
            m[GRAVEYARD_SLOT_OFFSET + (i - start)] = true;
        }
        if page > 0 {
            m[GRAVEYARD_PREV_PAGE] = true;
        }
        if end < total {
            m[GRAVEYARD_NEXT_PAGE] = true;
        }
    }

    #[cfg(feature = "python")]
    pub(crate) fn decision_mask(core: &Engine, page: usize) -> RuleResult<Mask> {
        Self::enumerate(core, page, |_, _| {})
    }

    pub fn action_mask(&mut self) -> Result<Mask, EngineError> {
        self.prepare_decision()?;
        Ok(self.decision.mask)
    }

    #[inline]
    pub(crate) fn action_mask_ref(&mut self) -> Result<&Mask, EngineError> {
        self.prepare_decision()?;
        Ok(&self.decision.mask)
    }

    pub fn legal_commands_cached(&mut self) -> Result<&[Command], EngineError> {
        self.prepare_decision()?;
        Ok(&self.decision.commands)
    }

    #[inline]
    pub(crate) fn cached_enhance_mask(&self, perspective: i64) -> Option<u16> {
        if perspective == self.core.current_player()
            && !self.truncated
            && !self.core.terminated()
            && self.decision.stamp == Some((self.core.state_version(), self.graveyard_page, self.truncated))
        {
            self.decision.enhance_mask
        } else {
            None
        }
    }

    pub(crate) fn encoded_commands(&self) -> impl Iterator<Item = (usize, &Command)> {
        debug_assert_eq!(self.decision.stamp, Some((self.core.state_version(), self.graveyard_page, self.truncated)));
        self.decision
            .indices
            .iter()
            .copied()
            .zip(&self.decision.commands)
            .filter(|(a, _)| *a != NOT_ENCODED)
            .map(|(a, c)| (a as usize, c))
    }

    pub fn special_command_at(&mut self, hand_index: usize, slot: usize) -> Option<Command> {
        if hand_index >= MAX_HAND || slot >= MAX_SPECIAL_MODES {
            return None;
        }
        self.prepare_decision().ok()?;
        self.decision.lookup(MODE_PLAY_OFFSET + hand_index * MAX_SPECIAL_MODES + slot).cloned()
    }

    pub(super) fn select_action(&mut self, action: usize) -> RuleResult<Selection> {
        if self.core.terminated() || self.truncated {
            return Err(EngineError::illegal_box("Cannot step a finished environment; call reset()"));
        }
        self.prepare_decision()?;
        if !self.decision.mask.get(action).copied().unwrap_or(false) {
            return Err(EngineError::illegal_box(format!("Illegal action: {action}")));
        }
        match action {
            GRAVEYARD_PREV_PAGE => Ok(Selection::Page(self.graveyard_page - 1)),
            GRAVEYARD_NEXT_PAGE => Ok(Selection::Page(self.graveyard_page + 1)),
            a if (GRAVEYARD_SLOT_OFFSET..MODE_PLAY_OFFSET).contains(&a) => {
                let req = self
                    .core
                    .state
                    .pending_choice()
                    .ok_or_else(|| EngineError::internal_box("Missing graveyard choice"))?;
                let i = self.graveyard_page * GRAVEYARD_PAGE_SIZE + action - GRAVEYARD_SLOT_OFFSET;
                let opt = req.options.get(i).ok_or_else(|| EngineError::internal_box("Invalid graveyard page"))?;
                Ok(Selection::Execute(Command::Choose { player_index: req.player_index, option_id: opt.option_id.clone() }))
            }
            _ => self
                .decision
                .lookup(action)
                .cloned()
                .map(Selection::Execute)
                .ok_or_else(|| EngineError::internal_box(format!("No command mapped to legal action {action}"))),
        }
    }
}
