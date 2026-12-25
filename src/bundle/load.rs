//! Loading is transactional. Parse and check disposable data first.
//! Only the single winning installation may allocate static references.
use super::*;
use crate::digest::sha256_hex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;

static INSTALL: Mutex<()> = Mutex::new(());
static BUNDLE: OnceLock<(PathBuf, Bundle)> = OnceLock::new();

pub fn bundle() -> &'static Bundle {
    &BUNDLE.get().expect("swb-core bundle not loaded; call load_bundle(path) first").1
}

pub fn is_loaded() -> bool {
    BUNDLE.get().is_some()
}

/// Inspect a candidate in the same process as a running engine. The
/// currently installed cards, if any, are neither read nor modified.
pub fn inspect_bundle(path: impl AsRef<Path>) -> Result<BundleReport, String> {
    let mut ready = Verified::read(path.as_ref())?;
    let mut report = BundleReport {
        format: ready.raw.format.clone(),
        rules_sha256: ready.raw.rules_sha256.clone(),
        source_sha256: ready.source_sha256,
        cards: ready.raw.cards.len(),
        collectible: ready.raw.cards.iter().filter(|c| c.is_collectible).count(),
        rules: ready.raw.rules.len(),
        ..Default::default()
    };
    ready.raw.programs(|ops| report.record(ops, 1));
    Ok(report)
}

#[derive(Debug, Default, serde::Serialize, PartialEq, Eq)]
pub struct BundleReport {
    pub format: String,
    pub rules_sha256: String,
    pub source_sha256: String,
    pub cards: usize,
    pub collectible: usize,
    pub rules: usize,
    pub operations: usize,
    pub max_depth: usize,
    pub depths: BTreeMap<usize, usize>,
    pub kinds: BTreeMap<&'static str, usize>,
}

impl BundleReport {
    fn record(&mut self, ops: &Ops, depth: usize) {
        for op in ops.iter() {
            self.operations += 1;
            *self.depths.entry(depth).or_default() += 1;
            self.max_depth = self.max_depth.max(depth);
            *self.kinds.entry(op.kind.as_str()).or_default() += 1;
            for child in op.branches() {
                self.record(child, depth + 1);
            }
        }
    }
}

pub fn load_bundle(path: &str) -> Result<&'static Bundle, String> {
    let requested = std::fs::canonicalize(path).map_err(|e| format!("resolve {path}: {e}"))?;
    if BUNDLE.get().is_none() {
        let _lock = INSTALL.lock().map_err(|_| "bundle installation panicked".to_string())?;
        if BUNDLE.get().is_none() {
            let ready = Verified::read(&requested)?;
            BUNDLE.get_or_init(|| (requested.clone(), ready.install()));
        }
    }
    let (loaded, b) = BUNDLE.get().expect("bundle installed");
    if *loaded != requested {
        return Err(format!("loaded bundle {} differs from {path}; use a separate process", loaded.display()));
    }
    Ok(b)
}

/// Only this module can construct a bundle ready to install.
struct Verified {
    raw: RawBundle,
    source_sha256: String,
    abilities: Vec<u64>,
    passives: HashMap<i64, passives::Passives>,
}

impl Verified {
    fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("parse {}: {e}", path.display()))
    }

    fn parse(text: &str) -> Result<Self, String> {
        // Preserve duplicate-key and unknown-field diagnostics by reading
        // directly from the original bytes before canonicalizing the payload.
        let raw: RawBundle = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if raw.format != "swb-core-bundle/1" {
            return Err(format!("unsupported bundle format {}", raw.format));
        }
        raw.validate_keys()?;
        let actual = payload_digest(text)?;
        if actual != raw.rules_sha256 {
            return Err(format!("rules_sha256 mismatch: declared {}, computed {actual}", raw.rules_sha256));
        }
        let printed: HashMap<_, _> = raw.cards.iter().map(|c| (c.card_id, c.card_type.as_str())).collect();
        for (id, modes) in &raw.play_modes {
            super::validate::validate_modes(*id, printed.get(id).copied(), modes)?;
        }
        let mut abilities = Vec::with_capacity(raw.cards.len());
        for c in &raw.cards {
            let mut bits = 0u64;
            for a in &c.abilities {
                let k =
                    AbilityKeyword::from_str_opt(a).ok_or_else(|| format!("card {}: unknown ability {a}", c.card_id))?;
                bits |= k.bit();
            }
            abilities.push(bits);
        }
        let mut passives = HashMap::default();
        for (id, rows) in &raw.passives {
            passives.insert(*id, passives::Passives::compile(*id, rows)?);
        }
        Ok(Self { raw, abilities, passives, source_sha256: sha256_hex(text.as_bytes()) })
    }
}

/// Format 1 hashes the canonical, recursively key-sorted rule content.
/// The source digest additionally covers provenance and exact formatting.
fn payload_digest(text: &str) -> Result<String, String> {
    let mut value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let fields = value.as_object_mut().ok_or("expected rule object")?;
    for k in ["format", "upstream", "upstream_commit", "rules_sha256"] {
        fields.remove(k);
    }
    value.sort_all_objects();
    let data = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    Ok(sha256_hex(&data))
}

impl RawBundle {
    /// Table owners of executable programs. Nested branches live in Op.
    fn programs(&mut self, mut f: impl FnMut(&mut Ops)) {
        for row in &mut self.rules {
            f(&mut row.operations);
        }
        for (_, modes) in &mut self.play_modes {
            for mode in modes {
                f(&mut mode.operations);
            }
        }
        for (_, e) in &mut self.emblem_defs {
            for trigger in &mut e.triggers {
                f(&mut trigger.operations);
            }
            f(&mut e.on_gain);
            f(&mut e.on_expire);
            f(&mut e.last_words);
        }
        for (_, rows) in &mut self.union_burst_defs {
            for r in rows {
                f(&mut r.operations);
            }
        }
        for (_, rows) in &mut self.listener_defs {
            for r in rows {
                f(&mut r.operations);
            }
        }
    }
}

fn pin(ops: &mut Ops) {
    if ops.is_empty() {
        return;
    }
    let program = ops
        .iter()
        .map(|r| {
            let mut op = (**r).clone();
            for child in op.branches_mut() {
                pin(child);
            }
            OpRef::S(Box::leak(Box::new(op)))
        })
        .collect();
    *ops = Ops::leak(program);
}

impl Verified {
    fn install(self) -> Bundle {
        let Self { mut raw, source_sha256, abilities, passives } = self;
        raw.programs(pin);
        let mut cards = Vec::with_capacity(raw.cards.len());
        let mut card_index = HashMap::default();
        let mut names = StdHashMap::new();
        let no_passives = passives::Passives::compile(0, &[]).expect("empty passive list");
        for (i, (c, abilities)) in raw.cards.into_iter().zip(abilities).enumerate() {
            let mut orig: Vec<&'static str> = c
                .keywords
                .iter()
                .map(|k| -> &'static str {
                    let n = kw::normalize_name(k);
                    Box::leak(n.to_string().into_boxed_str())
                })
                .collect();
            orig.sort();
            orig.dedup();
            let mut orig_rt: RtMask = 0;
            for k in &orig {
                if let Some(rt) = Rt::from_str_opt(k) {
                    orig_rt |= rt.bit();
                }
            }
            card_index.insert(c.card_id, i as u32);
            let name_index = *names.entry(c.name.clone()).or_insert(i as u32);
            cards.push(CardDef {
                is_follower: &*c.card_type == "随从",
                is_amulet: &*c.card_type == "护符",
                is_spell: &*c.card_type == "法术",
                card_id: c.card_id,
                card_set_id: c.card_set_id,
                class_id: c.class_id,
                class_name: c.class_name,
                name: c.name,
                cost: c.cost,
                card_type: c.card_type,
                attack: c.attack,
                life: c.life,
                keywords: c.keywords,
                support_level: c.support_level,
                is_collectible: c.is_collectible,
                fanfare_effects: c.fanfare_effects,
                ability_keywords: c.ability_keywords,
                tribe_id: c.tribe_id,
                tribe_name: c.tribe_name,
                abilities,
                orig_kw: orig,
                orig_rt,
                index: i as u32,
                name_index,
                has_listeners: false,
                listener_event_words: [0; LISTENER_EVENT_WORDS],
                board_listener_words: [0; LISTENER_EVENT_WORDS],
                hand_listener_words: [0; LISTENER_EVENT_WORDS],
                leader_listener_words: [0; LISTENER_EVENT_WORDS],
                passive: passives.get(&c.card_id).copied().unwrap_or(no_passives),
                flags: RuleFlags::default(),
            });
        }
        let mut rules = HashMap::default();
        for r in raw.rules {
            rules.insert((r.card_id, r.trigger), r.operations);
        }
        let mut emblem_defs = HashMap::default();
        let mut emblem_order = Vec::new();
        for (k, mut v) in raw.emblem_defs {
            if v.source_card_id > 0 {
                v.source_card_index = card_index.get(&v.source_card_id).copied();
            }
            let key: Str = Str::leak(&k);
            emblem_order.push(key.clone());
            emblem_defs.insert(key, &*Box::leak(Box::new(v)));
        }
        let faith_defs = raw
            .faith_defs
            .into_iter()
            .map(|(k, mut v)| {
                if v.source_card_id > 0 {
                    v.source_card_index = card_index.get(&v.source_card_id).copied();
                }
                (k, &*Box::leak(Box::new(v)))
            })
            .collect();
        let mut b = Bundle {
            format: raw.format,
            upstream_commit: raw.upstream_commit,
            rules_sha256: raw.rules_sha256,
            source_sha256,
            cards,
            card_index,
            rules,
            countdowns: raw.countdowns.into_iter().collect(),
            passives: raw.passives.into_iter().collect(),
            play_modes: raw.play_modes.into_iter().collect(),
            emblem_defs,
            emblem_order,
            fusion_defs: raw.fusion_defs.into_iter().collect(),
            invocation_defs: raw.invocation_defs.into_iter().collect(),
            activation_defs: raw.activation_defs.into_iter().collect(),
            faith_defs,
            union_burst_defs: raw.union_burst_defs.into_iter().collect(),
            listener_defs: raw
                .listener_defs
                .into_iter()
                .map(|(k, v)| (k, v.into_iter().map(|d| &*Box::leak(Box::new(d))).collect()))
                .collect(),
            listener_events: [false; EventType::ALL.len()],
            board_listener_events: [false; EventType::ALL.len()],
            hand_listener_events: [false; EventType::ALL.len()],
            leader_listener_events: [false; EventType::ALL.len()],
            intrinsic_keyword_defs: raw
                .intrinsic_keyword_defs
                .into_iter()
                .map(|(k, v)| (k, v.into_iter().map(|s| Str::leak(&s)).collect()))
                .collect(),
            vanilla_card_ids: raw.vanilla_card_ids,
            empty: crate::types::empty_ops(),
        };
        for d in b.listener_defs.values().flatten() {
            let idx = d.event as usize;
            b.listener_events[idx] = true;
            match d.zone {
                ListenerZone::Board => b.board_listener_events[idx] = true,
                ListenerZone::Hand => b.hand_listener_events[idx] = true,
                ListenerZone::LeaderArea => b.leader_listener_events[idx] = true,
            }
        }
        for i in 0..b.cards.len() {
            let cid = b.cards[i].card_id;
            let mut listener_event_words = [0; LISTENER_EVENT_WORDS];
            let mut board_listener_words = [0; LISTENER_EVENT_WORDS];
            let mut hand_listener_words = [0; LISTENER_EVENT_WORDS];
            let mut leader_listener_words = [0; LISTENER_EVENT_WORDS];
            for d in b.listeners_for(cid) {
                let event = d.event as usize;
                let bit = 1u64 << (event % 64);
                listener_event_words[event / 64] |= bit;
                match d.zone {
                    ListenerZone::Board => board_listener_words[event / 64] |= bit,
                    ListenerZone::Hand => hand_listener_words[event / 64] |= bit,
                    ListenerZone::LeaderArea => leader_listener_words[event / 64] |= bit,
                }
            }
            let flags = RuleFlags::compile(&b, cid);
            let c = &mut b.cards[i];
            c.flags = flags;
            c.has_listeners = listener_event_words.iter().any(|&word| word != 0);
            c.listener_event_words = listener_event_words;
            c.board_listener_words = board_listener_words;
            c.hand_listener_words = hand_listener_words;
            c.leader_listener_words = leader_listener_words;
        }
        b
    }
}
