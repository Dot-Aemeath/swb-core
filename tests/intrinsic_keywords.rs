//! Referencing or granting a keyword is distinct from having it.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::Engine;
use swb_core::eval::{ability_value_in, deck_filter_matches, hand_filter_matches_hand};
use swb_core::state::CardOrigin;
use swb_core::types::{DeckFilter, HandFilter};

#[test]
fn spells_and_amulets_only_have_their_own_keywords() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut errors = vec![];
    for (cid, word, expected) in [
        (10272310, "突进", false),
        (10321310, "守护", false),
        (10362210, "屏障", false),
        (10413310, "守护", false),
        (10413310, "突进", false),
        (10553310, "守护", false),
        (10562210, "守护", false),
        (10633310, "疾驰", false),
        (90021330, "突进", false),
        (90021340, "守护", false),
        (90054310, "突进", false),
        (90054320, "疾驰", false),
        (90064210, "灵气", true),
        (90071110, "突进", true),
        (10564110, "守护", true),
    ] {
        let c = bundle().card(cid).unwrap();
        let h = Engine::make_hand_card(c, 4, CardOrigin::Deck, None, &[]);
        let hf = HandFilter { keyword: Some(word.into()), ..Default::default() };
        let df = DeckFilter { keyword: Some(word.into()), ..Default::default() };
        let found = [
            ability_value_in(c, word),
            h.has_keyword(word),
            deck_filter_matches(&df, c),
            hand_filter_matches_hand(&hf, &h),
        ];
        if found != [expected; 4] {
            errors.push((cid, word, found));
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
}
