"""Inspect the current BLOOD migration work, independently of named coverage."""
import argparse
from pathlib import Path
import json
from collections import Counter
from capture import ROOT
from vectors import CASES

ASSIGNED = """
action_contract amulet_interactions attack_continuations combat_timing copy_candidates damage_triggers draw_interactions dynamic_amounts effect_evolution emblem_timing end_window exact_copies extra_pp faith_modes hand_cost_targets hand_listeners leader_death leader_max_health lethal_reactions live_rule_state play_trigger_ordering played_modes prior_attack rally_fanfare_self spellboost_timing target_bindings turn_boundary turn_order turn_resume
ambush_ability_damage banish_emblems checked_commands death_consistency death_positions departure_order drain_rules effect_destroy_immunity_grant evolve_keyword_loss follower_suppression hand_copy_and_zones kururu_health_decrease last_words_presence random_target_sets rush_grant_keeps_leader_attack transform_attack_state trigger_progress turn_ended_super_evolve_destroy
""".split()


def report(work, result, emitted=()):
    passed = set((work/(result+".passed")).read_text().splitlines())
    errors = json.loads((work/"errors.json").read_text())
    diffs = json.loads((work/(result+".json")).read_text())
    matches = {}
    for suite in ASSIGNED:
        for name in CASES[suite]:
            case = suite+"::"+name
            if case in emitted:
                state, detail = "native", emitted[case]
            elif case in passed:
                state, detail = "trace-pass", None
            elif case in diffs:
                state, detail = "trace-difference", diffs[case][0]
            else:
                state, detail = "manual", errors.get(case,"non-command test or capture in progress")
            matches[case] = {"state":state, "detail":detail}
    return {"note":"Trace status measures decision replay only. Native ports require all original assertions.",
            "run":result,"total":len(matches),"stats":dict(Counter(o['state'] for o in matches.values())),
            "cases":matches}


if __name__ == "__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("work",type=Path)
    p.add_argument("result")
    p.add_argument("out",type=Path)
    args=p.parse_args()
    import re
    tests={}
    for file in [*ROOT.glob("*_tests.blood"), *(ROOT/"fixtures").glob("*_tests.blood")]:
        for no,line in enumerate(file.read_text().splitlines(),1):
            if m:=re.match(r'^test "([^"]+::[^"]+)"',line):
                if m[1] in tests:
                    raise ValueError(f"duplicate test {m[1]}")
                tests[m[1]]=str(file.relative_to(ROOT))+":"+str(no)
    summary=report(args.work,args.result,tests)
    print(summary["stats"])
    args.out.write_text(json.dumps(summary,indent=2)+"\n")
