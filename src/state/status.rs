//! Lifecycle of the match at a decision boundary. There is exactly one
//! phase. A request and a winner cannot coexist, even on a cloned branch.
use super::*;

#[derive(Clone, Debug)]
pub enum MatchStatus {
    Main,
    Choosing(Box<ChoiceRequest>),
    Finished { winner: i64 },
}

impl GameState {
    pub fn status(&self) -> &MatchStatus {
        &self.status
    }

    pub fn phase(&self) -> Phase {
        match &self.status {
            MatchStatus::Main => Phase::Main,
            MatchStatus::Choosing(req) if req.continuation_id == ChoiceOrigin::Mulligan => Phase::Mulligan,
            MatchStatus::Choosing(_) => Phase::AwaitingChoice,
            MatchStatus::Finished { .. } => Phase::Finished,
        }
    }

    pub fn winner(&self) -> Option<i64> {
        match self.status {
            MatchStatus::Finished { winner } => Some(winner),
            _ => None,
        }
    }

    pub fn terminated(&self) -> bool {
        matches!(self.status, MatchStatus::Finished { .. })
    }

    pub fn pending_choice(&self) -> Option<&ChoiceRequest> {
        match &self.status {
            MatchStatus::Choosing(req) => Some(req),
            _ => None,
        }
    }

    /// Scenario editing only. Call Env::invalidate_decision after manual edits.
    pub fn pending_choice_mut(&mut self) -> Option<&mut ChoiceRequest> {
        match &mut self.status {
            MatchStatus::Choosing(req) => Some(req),
            _ => None,
        }
    }

    pub fn install_scenario_choice(&mut self, req: ChoiceRequest) -> RuleResult {
        if !matches!(req.continuation_id, ChoiceOrigin::Scenario(_)) {
            return Err(Box::new(EngineError::Illegal("Expected a scenario choice".into())));
        }
        self.present_choice(req)?;
        Ok(())
    }

    pub(crate) fn present_choice(&mut self, req: ChoiceRequest) -> RuleResult {
        if !matches!(req.player_index, 0 | 1) {
            return Err(EngineError::invariant("choice owner must be a player"));
        }
        if !matches!(self.status, MatchStatus::Main) {
            return Err(EngineError::invariant(format!(
                "request {} cannot replace phase {}",
                req.request_id,
                self.phase().as_str()
            )));
        }
        self.status = MatchStatus::Choosing(Box::new(req));
        Ok(())
    }

    pub(crate) fn take_choice(&mut self) -> RuleResult<ChoiceRequest> {
        match std::mem::replace(&mut self.status, MatchStatus::Main) {
            MatchStatus::Choosing(req) => Ok(*req),
            old => {
                self.status = old;
                Err(EngineError::invariant(format!("no choice in phase {}", self.phase().as_str())))
            }
        }
    }

    pub(crate) fn finish(&mut self, winner: i64) -> RuleResult {
        if !matches!(winner, 0 | 1) {
            return Err(EngineError::invariant(format!("invalid winner {winner}")));
        }
        if !self.terminated() {
            self.status = MatchStatus::Finished { winner };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_terminal_result_wins_even_if_a_later_check_disagrees() {
        let mut st = GameState::empty();
        st.present_choice(ChoiceRequest {
            continuation_id: ChoiceOrigin::Scenario("test"),
            player_index: 0,
            prompt: "choose".into(),
            options: vec![ChoiceOption::simple("ok", "OK")],
            choice_kind: ChoiceKind::Generic,
            request_id: 1,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })
        .unwrap();
        let mut branch = st.clone();
        assert_eq!(st.phase(), Phase::AwaitingChoice);
        assert_eq!(branch.take_choice().unwrap().request_id, 1);
        assert_eq!(branch.phase(), Phase::Main);
        st.finish(1).unwrap();
        assert!(st.pending_choice().is_none());
        assert_eq!(st.phase(), Phase::Finished);
        st.finish(0).unwrap();
        assert_eq!(st.winner(), Some(1));
        assert_eq!(branch.winner(), None);
    }
}
