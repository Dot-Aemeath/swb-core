"""Replay combat fixtures against just the Blood shared library. No Rust import."""
import json
from pathlib import Path
import swb_native as blood


def replay(path):
    case = json.loads(path.read_bytes())
    factory = blood.Game.from_custom_decks if case["custom"] else blood.Game
    g = factory(*case["decks"], case["seed"])
    g.set_record_events(True)
    g.reset(case["seed"])
    for index, action in enumerate(case["actions"], 1):
        if action not in g.legal_actions():
            raise AssertionError((path.name, index, action, g.legal_actions()))
        g.step(action)
        events = json.loads(g.drain_events())
    if events != case["expected"]:
        raise AssertionError((path.name, events, case["expected"]))
    if case["seed"] == 2630 and g.observation_v4(1)[345] != 0:
        raise AssertionError("Victoria left an extra attack on a terminal board")
    if case["seed"] == 20197 and g.observation_v4(0)[343] & 1:
        raise AssertionError("A summon listener ran after lethal damage")
    return len(case["actions"])


if __name__ == "__main__":
    blood.load_bundle(str(blood.ROOT.parent / "swb-core/data/bundle.json"))
    cases = sorted(Path(__file__).with_name("fixtures").glob("combat_*.json"))
    if not cases:
        raise RuntimeError("No frozen combat cases")
    for path in cases:
        print(path.stem, replay(path), "commands matched")
