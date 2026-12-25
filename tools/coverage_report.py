"""Inventory of executable cards and independent fixture coverage."""
import argparse
import json
from collections import Counter
from compile_rules import bundle, CARDS, FILE, ROOT, rules


def inventory():
    supported = {row["id"] for row in json.loads((ROOT / "supported.json").read_bytes())}
    fixtures = json.loads((FILE.parent / "decks/fixtures.json").read_bytes())
    fields = ("passives","play_modes","fusion_defs","invocation_defs","faith_defs",
              "union_burst_defs","listener_defs","activation_defs","countdowns")
    tables = {name:set(dict(bundle[name])) for name in fields}
    missing = []
    for cid, card in CARDS.items():
        if cid in supported:
            continue
        ops = {r["trigger"]:[o["kind"] for o in r["operations"]] for r in rules[cid]}
        missing.append(dict(id=cid,name=card["name"],type=card["card_type"],operations=ops,
                            tables=[name for name,ids in tables.items() if cid in ids]))
    decks = []
    for deck in fixtures:
        slots = Counter(deck["card_ids"])
        absent = {cid:n for cid,n in slots.items() if cid not in supported}
        decks.append(dict(name=deck["name"],supported_slots=sum(slots.values())-sum(absent.values()),
                          missing=[dict(id=cid,name=CARDS[cid]["name"],copies=n) for cid,n in absent.items()]))
    assert len(supported)+len(missing)==len(CARDS)
    return dict(total=len(CARDS),executable=len(supported),
                collectible=sum(CARDS[cid]["is_collectible"] for cid in supported),
                missing_types=Counter(item["type"] for item in missing), fixtures=decks, missing=missing)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--require-full",action="store_true")
    args=parser.parse_args()
    report=inventory()
    (ROOT/"coverage.json").write_text(json.dumps(report,indent=2,ensure_ascii=False)+"\n",
                                     encoding="utf8",newline="\n")
    print(report["executable"],"/",report["total"],"collectible",report["collectible"],
          "missing",dict(report["missing_types"]))
    for deck in report["fixtures"]:
        print(deck["name"],deck["supported_slots"],"/40")
    if args.require_full and report["missing"]:
        raise SystemExit("Incomplete native rule coverage")
