//! Amulets and accessors shared by both kinds of board permanent.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Amulet {
    /// Python object identity (not part of the fingerprint).
    pub oid: u64,
    pub definition: Card,
    pub entity_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub countdown: Option<i64>,
    pub play_mode_id: Option<Str>,
    pub earth_sigil_count: i64,
    pub clue_count: i64,
    pub entered_turn: i64,
    pub activated_turn: Option<i64>,
    pub pending_destroy: bool,
}

impl Amulet {
    pub fn with_oid(mut self, oid: u64) -> Self {
        self.oid = oid;
        self
    }
    pub fn new(definition: Card, entity_id: i64, origin: CardOrigin) -> Amulet {
        Amulet {
            oid: 0,
            definition,
            entity_id,
            origin,
            source_origin: None,
            fused_material_ids: vec![],
            countdown: None,
            play_mode_id: None,
            earth_sigil_count: 0,
            clue_count: 0,
            entered_turn: 0,
            activated_turn: None,
            pending_destroy: false,
        }
    }
    pub fn effective_base_cost(&self) -> i64 {
        self.play_mode_id
            .as_deref()
            .and_then(|id| crate::forms::PlayedForm::resolve(self.definition, id))
            .map_or(self.definition.cost, |form| form.base_cost())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "Keep each unit inline in the five-slot board to avoid an allocation per unit on each search fork."
)]
pub enum BoardCard {
    Unit(Unit),
    Amulet(Amulet),
}

impl BoardCard {
    #[inline]
    pub fn pending_death(&self) -> bool {
        match self {
            BoardCard::Unit(u) => u.health <= 0,
            BoardCard::Amulet(a) => a.pending_destroy,
        }
    }

    #[inline]
    pub fn oid(&self) -> u64 {
        match self {
            BoardCard::Unit(u) => u.oid,
            BoardCard::Amulet(a) => a.oid,
        }
    }
    #[inline]
    pub fn entity_id(&self) -> i64 {
        match self {
            BoardCard::Unit(u) => u.entity_id,
            BoardCard::Amulet(a) => a.entity_id,
        }
    }
    #[inline]
    pub fn definition(&self) -> Card {
        match self {
            BoardCard::Unit(u) => u.definition,
            BoardCard::Amulet(a) => a.definition,
        }
    }
    #[inline]
    pub fn effective_card_type(&self) -> &'static str {
        match self {
            BoardCard::Unit(_) => "随从",
            BoardCard::Amulet(_) => "护符",
        }
    }
    #[inline]
    pub fn effective_base_cost(&self) -> i64 {
        match self {
            BoardCard::Unit(u) => u.definition.cost,
            BoardCard::Amulet(a) => a.effective_base_cost(),
        }
    }
    pub fn origin(&self) -> CardOrigin {
        match self {
            BoardCard::Unit(u) => u.origin,
            BoardCard::Amulet(a) => a.origin,
        }
    }
    pub fn source_origin(&self) -> Option<CardOrigin> {
        match self {
            BoardCard::Unit(u) => u.source_origin,
            BoardCard::Amulet(a) => a.source_origin,
        }
    }
    pub fn fused_material_ids(&self) -> &Vec<i64> {
        match self {
            BoardCard::Unit(u) => &u.fused_material_ids,
            BoardCard::Amulet(a) => &a.fused_material_ids,
        }
    }
    pub fn fused_material_ids_mut(&mut self) -> &mut Vec<i64> {
        match self {
            BoardCard::Unit(u) => &mut u.fused_material_ids,
            BoardCard::Amulet(a) => &mut a.fused_material_ids,
        }
    }
    #[inline]
    pub fn is_unit(&self) -> bool {
        matches!(self, BoardCard::Unit(_))
    }
    #[inline]
    pub fn as_unit(&self) -> Option<&Unit> {
        match self {
            BoardCard::Unit(u) => Some(u),
            _ => None,
        }
    }
    #[inline]
    pub fn as_unit_mut(&mut self) -> Option<&mut Unit> {
        match self {
            BoardCard::Unit(u) => Some(u),
            _ => None,
        }
    }
    #[inline]
    pub fn as_amulet(&self) -> Option<&Amulet> {
        match self {
            BoardCard::Amulet(a) => Some(a),
            _ => None,
        }
    }
    #[inline]
    pub fn as_amulet_mut(&mut self) -> Option<&mut Amulet> {
        match self {
            BoardCard::Amulet(a) => Some(a),
            _ => None,
        }
    }
    /// `getattr(entity, "has_keyword")` semantics (amulets lack it).
    pub fn has_keyword(&self, kw: &str) -> Option<bool> {
        self.as_unit().map(|u| u.has_keyword(kw))
    }
}
