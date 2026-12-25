"""Reproduce the read-only Winterfest card index from the public Cygames feeds.

No network access takes place at build time.  The downloaded JSON stays in the
cache directory. Only the rule-relevant fields and content digests go into the
small checked-in index. The historical client data is read in immutable mode.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import sqlite3
import urllib.request

_DATA = Path(__file__).resolve().parents[3] / "swb-core" / "data"
BASE = _DATA / "archive" / "bundle-982.json" if (_DATA / "archive" / "bundle-982.json").is_file() else _DATA / "bundle.json"
INDEX = Path(__file__).with_name("official.json")
ORIGIN = "https://shadowverse-wb.com"
PACK = ORIGIN + "/web/CardSet/cardList?card_set_id={}"
ARTICLE = ORIGIN + "/web/Information/detail?id={}"
NOTICE = "01M9HVRAVJDPZFZDZJFF4HRNRV"
MAINTENANCE = "01M97AEKPSAMH06D1A0JMPXHWB"
OLD_DATABASE = "08fed0c8fed2b90fafab4597d0f7aa69aa534e4536206fa9363012bfc9aafe17"
CARD_TYPES = {1: "随从", 2: "护符", 3: "护符", 4: "法术"}
EFFECT_TYPES = {1: "纹章", 2: "结晶", 3: "激奏", 4: "信仰"}
LANGUAGES = ("chs", "ja", "en", "cht")
EXTRA_IDS = (90001120, 90001130, 90001140, 90064220)
CRYSTAL_IDS = {11144122: 11144120}
CENTRAL_FIELDS = ("card_id", "card_set_id", "name", "class", "tribes", "type",
                  "cost", "atk", "life", "is_token", "skill_text")


def require(test, description):
    if not test:
        raise ValueError(description)


def digest(data):
    encoded = json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(encoded.encode("utf-8")).hexdigest()


def plain(text):
    return re.sub(r"<[^>]*>|\s+", "", text or "")


def fetch(cache: Path):
    cache.mkdir(parents=True, exist_ok=True)
    resources = [(f"{i}-chs.json", PACK.format(i), "chs") for i in range(10000, 10012)]
    resources.extend((f"10011-{lang}.json", PACK.format(10011), lang) for lang in LANGUAGES[1:])
    resources.extend([("news-chs.json", ARTICLE.format(NOTICE), "chs"),
                      ("maintenance.json", ARTICLE.format(MAINTENANCE), "chs")])
    for name, url, lang in resources:
        target = cache / name
        if target.exists():
            continue
        req = urllib.request.Request(url, headers={"Lang": lang, "Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=30) as response:
            raw = response.read()
        require(json.loads(raw)["data_headers"]["result_code"] == 1, f"feed failed: {url}")
        with target.open("xb") as f:
            f.write(raw)


def read(cache: Path, name: str):
    wrapper = json.loads((cache / name).read_bytes())
    require(wrapper["data_headers"]["result_code"] == 1, f"{name} is not a successful response")
    return wrapper["data"]


def details(data):
    return {int(k): v["common"] for k, v in data["card_details"].items()}


def effects(data):
    return {int(k): v for k, v in (data["specific_effect_card_info"] or {}).items()}


def collectible(data):
    return [int(card["card_id"]) for group in data["card_list_by_class_id"] for card in group["card_ids"]]


def mechanics(data):
    # Exclude URLs, image identifiers, flavour text, advertising and timestamps.
    return {
        "details": {k: {field: c[field] for field in CENTRAL_FIELDS} for k, c in details(data).items()},
        "collectible": sorted(collectible(data)),
        "effects": effects(data),
    }


def facts(c):
    return (c["card_id"], c["card_set_id"], c["class"], c["type"], c["cost"],
            c["atk"], c["life"], c["tribes"], c["is_token"])


def compile_index(cache: Path, bundle: dict) -> dict:
    existing = {c["card_id"]: c for c in bundle["cards"]}
    source = {lang: read(cache, f"10011-{lang}.json") for lang in LANGUAGES}
    official = source["chs"]
    cards = details(official)
    specials = effects(official)
    main = sorted(collectible(official))
    require(len(set(main)) == len(main) == 78, "expected 78 distinct constructed cards")
    require(Counter(cards[i]["class"] for i in main) == {0: 8, **dict.fromkeys(range(1, 8), 10)},
            "unexpected pack distribution")
    require(len(cards) == 108 and len(set(cards) & set(existing)) == 25, "related card inventory changed")
    require(set(cards) - existing.keys() - set(main) == set(EXTRA_IDS) | CRYSTAL_IDS.keys(),
            "new token or alternate form requires an explicit mapping")
    require({i for i, e in specials.items() if e["specific_effect_type"] == 2} == CRYSTAL_IDS.keys(),
            "crystal list changed")
    require(sum(e["specific_effect_type"] == 1 for e in specials.values()) == 9, "crest list changed")
    for lang, raw in source.items():
        require(sorted(collectible(raw)) == main, f"constructed IDs differ for {lang}")
        require({cid: facts(c) for cid, c in details(raw).items()} ==
                {cid: facts(c) for cid, c in cards.items()}, f"card facts differ for {lang}")
        require({i: (v["specific_effect_type"], v["cost"]) for i, v in effects(raw).items()} ==
                {i: (v["specific_effect_type"], v["cost"]) for i, v in specials.items()},
                f"special forms differ for {lang}")

    update = read(cache, "news-chs.json")
    old_facts = details(read(cache, "10003-chs.json"))[10361120]
    new_text = plain(old_facts["skill_text"]).removeprefix("【守护】")
    require(old_facts["name"] == "圣骑士团员" and "自己的每回合中可触发1次" in new_text and
            new_text in plain(update["message"]), "the live card and change notice disagree")
    rows = []
    for cid in main + list(EXTRA_IDS):
        c = cards[cid]
        require(c["is_token"] == (cid in EXTRA_IDS) and len(c["tribes"]) == 1, f"unexpected type: {cid}")
        terms = set(re.findall(r"<color=Keyword>(.*?)</color>", c["skill_text"]))
        # Include form keywords as the legacy database does, keeping intrinsic
        # battle keywords separate when an ability only gives them to others.
        if cid + 2 in specials:
            special = specials[cid + 2]
            terms.update(re.findall(r"<color=Keyword>(.*?)</color>", special["skill_text"]))
            if special["specific_effect_type"] == 1:
                terms.add("纹章")
        rows.append([cid, c["name"], c["card_set_id"], c["class"], CARD_TYPES[c["type"]],
                     c["cost"], c["atk"], c["life"], c["tribes"][0], sorted(terms)])
    return {
        "set": 10011, "notice": NOTICE, "balance_text_sha256": digest(new_text),
        "locale_sha256": {lang: digest(mechanics(raw)) for lang, raw in source.items()},
        "tribes": {key: value for key, value in official["tribe_names"].items() if key != "0"},
        "crests": sorted(i for i, x in specials.items() if x["specific_effect_type"] == 1),
        "crystals": {str(k): v for k, v in CRYSTAL_IDS.items()},
        "extra_ids": list(EXTRA_IDS),
        "columns": ["id", "name", "set", "class", "type", "cost", "attack", "life", "tribe", "terms"],
        "cards": rows,
    }


def audit_legacy(cache: Path, bundle: dict, db: Path | None = None):
    """Compare the affected data with the pinned bundle and optional archived source texts."""
    existing = {c["card_id"]: c for c in bundle["cards"]}
    packs = [read(cache, f"{i}-chs.json") for i in range(10000, 10011)]
    by_id = {cid: c for p in packs for cid, c in details(p).items()}
    secondary = {eid: x for p in packs for eid, x in effects(p).items()}
    constructed = {cid for p in packs for cid in collectible(p)}
    crystals = {eid for eid, v in secondary.items() if v["specific_effect_type"] == 2}
    require(by_id.keys() - crystals == existing.keys(), "old IDs changed")
    require(constructed == {cid for cid, c in existing.items() if c["is_collectible"]},
            "constructed eligibility changed")
    for cid, c in existing.items():
        u = by_id[cid]
        current = (u["name"], u["card_set_id"], u["class"], CARD_TYPES[u["type"]], u["cost"],
                   u["atk"], u["life"], u["tribes"])
        previous = (c["name"], c["card_set_id"], c["class_id"], c["card_type"], c["cost"],
                    c["attack"] or 0, c["life"] or 0, [c["tribe_id"]])
        require(current == previous, f"base facts differ for {cid}: {current} vs {previous}")
    result = {
        "old_cards": len(existing), "constructed": len(constructed), "crystal_forms": len(crystals),
        "special_effects": len(secondary), "old_base_fact_changes": [],
        "old_feed_sha256": digest([mechanics(p) for p in packs]),
    }
    if db is None:
        return result
    require(hashlib.sha256(db.read_bytes()).hexdigest() == OLD_DATABASE, "unexpected legacy snapshot")
    text = defaultdict(list)
    alt = set()
    con = sqlite3.connect(db.resolve().as_uri() + "?mode=ro&immutable=1", uri=True)
    try:
        for cid, row in con.execute("SELECT card_id,text_chs FROM skill_texts ORDER BY card_id,position"):
            text[cid].append(row or "")
        for cid, mode, cost, row in con.execute("SELECT card_id,mode_type,cost,text_chs FROM alt_modes"):
            alt.add((cid, mode, cost, plain(row)))
    finally:
        con.close()
    differences = sorted(cid for cid in existing
                         if plain("".join(text[cid])) != plain(by_id[cid]["skill_text"]))
    today = {(i - (i % 10), EFFECT_TYPES[e["specific_effect_type"]], e["cost"], plain(e["skill_text"]))
             for i, e in secondary.items()}
    require(today == alt, "alternate ability wording or cost changed")
    require(differences == [10361120, 10842310, 10901310, 10953110, 11073110],
            f"unexpected skill text changes: {differences}")
    maintenance = plain(read(cache, "maintenance.json")["message"])
    require("卡牌能力没有变更" in maintenance and
            all(existing[i]["name"] in maintenance for i in (10842310, 10953110, 11073110)),
            "maintenance notice no longer lists the three wording changes")
    result.update(legacy_database_sha256=OLD_DATABASE, legacy_skill_text_changes=differences,
                  alternate_changes=[], constructed_balance_change=[10361120])
    return result


def render(index: dict) -> str:
    lines = json.dumps({k: v for k, v in index.items() if k != "cards"},
                       indent=2, ensure_ascii=False).splitlines()[:-1]
    lines[-1] += ","
    lines.append('  "cards": [')
    lines.append(",\n".join("    " + json.dumps(row, ensure_ascii=False) for row in index["cards"]))
    lines.extend(["  ]", "}", ""])
    return "\n".join(lines)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache", type=Path, required=True)
    p.add_argument("--legacy-db", type=Path)
    p.add_argument("--download", action="store_true", help="fetch missing official public JSON into --cache")
    p.add_argument("--write", action="store_true", help="explicitly regenerate the release facts after review")
    args = p.parse_args()
    if args.download:
        fetch(args.cache)
    bundle = json.loads(BASE.read_bytes())
    report = audit_legacy(args.cache, bundle, args.legacy_db)
    idx = compile_index(args.cache, bundle)
    data = render(idx)
    if args.write:
        INDEX.write_text(data, encoding="utf-8", newline="\n")
    else:
        require(INDEX.read_text(encoding="utf-8") == data, "release index has drifted")
    print(json.dumps(dict(report, new_cards=len(idx["cards"]), index_sha256=digest(idx)),
                     ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
