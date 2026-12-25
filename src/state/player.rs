//! Per-player resources, zones, histories and counters.
use super::*;

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub deck: DrawPile,
    pub class_id: i64,
    pub class_name: Str,
    pub hand: Vec<HandCard>,
    pub board: Vec<BoardCard>,
    pub graveyard: Hist<GraveyardCard>,
    pub banished: Hist<Card>,
    pub emblems: Vec<EmblemInstance>,
    pub faiths: Vec<FaithInstance>,
    pub fusion_materials: Hist<FusionMaterial>,
    pub health: i64,
    pub max_health: i64,
    pub max_mana: i64,
    pub mana: i64,
    pub extra_pp_available: bool,
    pub extra_pp_uses: i64,
    pub extra_pp_refresh_done: bool,
    pub extra_pp_active_turn: Option<i64>,
    pub extra_pp_pending: bool,
    pub fatigue: i64,
    pub empty_deck_outcome: EmptyDeckOutcome,
    pub evolution_points: i64,
    pub super_evolution_points: i64,
    pub turns_started: i64,
    pub evolved_this_turn: bool,
    pub super_evolved_this_turn: bool,
    pub followers_evolved_this_match: i64,
    pub cards_played_this_turn: i64,
    pub follower_attacks_this_turn: i64,
    pub followers_destroyed_this_turn: i64,
    pub cards_used_this_turn: Vec<Card>,
    pub attackers_this_turn: Vec<Card>,
    pub amulets_activated_this_turn: Vec<Card>,
    pub follower_leader_attacks_this_turn: i64,
    pub follower_leader_attacks_last_turn: i64,
    /// Cards played this match (not fingerprinted upstream).
    pub plays: PlayHistory,
    /// Public evidence for deck inference, kept independently of private zone changes.
    pub revealed_cards: Hist<Card>,
    /// Visible before the opening deal. A partial live position may omit it.
    pub initial_deck_size: Option<usize>,
    pub hand_links: Hist<Vec<HandLink>>,
    /// A half-open range of known and unknown cards whose interleaving
    /// is not public. Later additions do not enlarge this range.
    pub hand_span: Option<[usize; 2]>,
    /// Public reductions on independent copies whose exact position
    /// was lost after another face-down card left the hand.
    pub unplaced_copy_discounts: Hist<i64>,
    pub deck_changes: Hist<DeckChange>,
    pub cooperation: i64,
    pub shadows: i64,
    pub leader_barrier_charges: i64,
    pub leader_damage_modifiers: Vec<LeaderDamageModifier>,
    pub leader_damaged_this_turn: bool,
    pub next_graveyard_sequence: i64,
    pub next_emblem_sequence: i64,
    pub next_faith_sequence: i64,
    pub next_fusion_sequence: i64,
}

pub fn reached_name_limit(history: &[Card], card: Card) -> bool {
    history.len() >= 20 && history.iter().filter(|c| c.name == card.name).take(20).count() == 20
}

impl PlayerState {
    // Callers may construct a smaller scenario by replacing the whole
    // hand. A previous interval cannot address cards beyond that hand.
    pub(crate) fn public_hand_span(&self) -> Option<[usize; 2]> {
        self.hand_span.filter(|&[lo, hi]| hi <= self.hand.len() && hi.saturating_sub(lo) > 1)
    }

    // A subject revealed at fusion has a public consumption sequence,
    // independent of its original position among the face-down cards.
    #[cfg(feature = "environment")]
    pub(crate) fn public_hand_order(&self, h: &HandCard) -> (u8, i64, i64) {
        if !h.public_known {
            return (0, 0, 0);
        }
        let Some(&id) = h.fused_material_ids.last() else { return (1, 0, 0) };
        let serial = self.fusion_materials.iter().find(|m| m.entity_id == id).map_or(0, |m| m.consumed_sequence);
        (2, serial, h.card_id())
    }

    /// Canonical public slots preserve the order within each group. They
    /// do not identify where the original hand lost a card.
    #[cfg(feature = "environment")]
    pub(crate) fn visible_hand(&self, own: bool) -> std::borrow::Cow<'_, [HandCard]> {
        if !own {
            if let Some([lo, hi]) = self.public_hand_span() {
                let key = |c: &HandCard| self.public_hand_order(c);
                if self.hand[lo..hi].is_sorted_by_key(key) {
                    return std::borrow::Cow::Borrowed(&self.hand);
                }
                let mut hand = self.hand.clone();
                hand[lo..hi].sort_by_key(key);
                return std::borrow::Cow::Owned(hand);
            }
        }
        std::borrow::Cow::Borrowed(&self.hand)
    }

    /// An operation tied to an uncertain physical position cannot expose
    /// which card occupied it. Retire only the affected interval.
    pub(crate) fn retire_hand_span(&mut self) {
        let span = self.public_hand_span();
        self.hand_span = None;
        let Some([lo, hi]) = span else { return };
        for h in &mut self.hand[lo..hi] {
            h.public_known = false;
            h.public_runtime = None;
            h.copy_source = None;
        }
        self.hand_links = Default::default();
    }

    pub(crate) fn deck_step(&self) -> usize {
        self.deck_changes.iter().rposition(|op| !matches!(op, DeckChange::Shown { .. })).map_or(0, |i| i + 1)
    }

    pub fn new(deck: Vec<DeckEntry>, class_id: i64, class_name: Str) -> Self {
        PlayerState {
            initial_deck_size: (!deck.is_empty()).then_some(deck.len()),
            hand_links: Default::default(),
            hand_span: None,
            unplaced_copy_discounts: Default::default(),
            deck: deck.into(),
            class_id,
            class_name,
            hand: vec![],
            board: vec![],
            graveyard: Default::default(),
            banished: Default::default(),
            emblems: vec![],
            faiths: vec![],
            fusion_materials: Default::default(),
            health: 20,
            max_health: 20,
            max_mana: 0,
            mana: 0,
            extra_pp_available: false,
            extra_pp_uses: 0,
            extra_pp_refresh_done: false,
            extra_pp_active_turn: None,
            extra_pp_pending: false,
            fatigue: 0,
            empty_deck_outcome: EmptyDeckOutcome::Defeat,
            evolution_points: 2,
            super_evolution_points: 2,
            turns_started: 0,
            evolved_this_turn: false,
            super_evolved_this_turn: false,
            followers_evolved_this_match: 0,
            cards_played_this_turn: 0,
            follower_attacks_this_turn: 0,
            followers_destroyed_this_turn: 0,
            cards_used_this_turn: vec![],
            attackers_this_turn: vec![],
            amulets_activated_this_turn: vec![],
            follower_leader_attacks_this_turn: 0,
            follower_leader_attacks_last_turn: 0,
            plays: PlayHistory::default(),
            revealed_cards: Default::default(),
            deck_changes: Default::default(),
            cooperation: 0,
            shadows: 0,
            leader_barrier_charges: 0,
            leader_damage_modifiers: vec![],
            leader_damaged_this_turn: false,
            next_graveyard_sequence: 1,
            next_emblem_sequence: 1,
            next_faith_sequence: 1,
            next_fusion_sequence: 1,
        }
    }
    pub fn add_shadows(&mut self, amount: i64) {
        assert!(amount >= 0, "shadows increase must be non-negative");
        self.shadows += amount;
    }
    pub fn consume_shadows(&mut self, amount: i64) -> bool {
        assert!(amount >= 0);
        if self.shadows < amount {
            return false;
        }
        self.shadows -= amount;
        true
    }
    pub fn add_cooperation(&mut self, amount: i64) {
        assert!(amount >= 0);
        self.cooperation += amount;
    }
    pub fn add_combo(&mut self, amount: i64) {
        assert!(amount >= 0);
        self.cards_played_this_turn += amount;
    }
    pub fn expire_leader_damage_modifiers(&mut self, duration: ModifierDuration, player_index: i64) {
        self.leader_damage_modifiers.retain(|m| !(m.lifetime.expires_at(duration, player_index)));
    }
    pub fn earth_sigils(&self) -> i64 {
        self.board.iter().filter_map(|e| e.as_amulet()).map(|a| a.earth_sigil_count).sum()
    }
    pub fn clues(&self) -> i64 {
        self.board.iter().filter_map(|e| e.as_amulet()).map(|a| a.clue_count).sum()
    }
}
