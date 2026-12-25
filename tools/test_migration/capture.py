"""Reproduce BLOOD's action fixtures from a clean copy of the pinned Rust tests."""
from __future__ import annotations

import argparse
from pathlib import Path
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REF = ROOT.parent / "swb-core"
SUITES = """
action_contract amulet_interactions attack_capacity attack_continuations attack_floor
combat_timing copy_candidates damage_triggers draw_interactions dynamic_amounts
effect_evolution emblem_timing end_window entry_history exact_copies extra_pp
faith_modes hand_cost_targets hand_listeners hand_runtime leader_death leader_max_health
lethal_reactions live_rule_state play_trigger_ordering played_modes prior_attack
rally_fanfare_self spellboost_timing target_bindings turn_boundary turn_order turn_resume
""".split()


def instrument(path: Path):
    def patch(name: str, *replacements):
        src = (REF / "src" / name).read_text()
        for old, new in replacements:
            if src.count(old) != 1:
                raise ValueError((name, old))
            src = src.replace(old, new)
        (path / "src" / name).write_text(src)

    if not (path / "Cargo.toml").is_file():
        for sub in ("src", "tests", "data", "examples"):
            shutil.copytree(REF / sub, path / sub)
        for file in ("Cargo.lock", "Cargo.toml"):
            shutil.copyfile(REF / file, path / file)

    original = (REF / "src/lib.rs").read_text()
    (path / "src/lib.rs").write_text(original + "\nmod fixture_capture;\n")
    shutil.copyfile(HERE / "capture.rs", path / "src/fixture_capture.rs")
    patch("engine/commands.rs", (
        "        self.resolve_command(command).map_err(|e| *e)",
        """        let tape=crate::fixture_capture::command(self,command);
        let result=self.resolve_command(command).map_err(|e| *e);
        crate::fixture_capture::end(self,0,tape,result.is_ok());
        result"""))
    patch("env.rs", (
        """        let selection = self.select_action(action)?;
        self.apply_selection(action, selection)""",
        """        let tape=crate::fixture_capture::begin(&mut self.core,self.graveyard_page,action);
        let result=self.select_action(action).map_err(|e|*e).and_then(|selection|self.apply_selection(action, selection));
        crate::fixture_capture::end(&mut self.core,self.graveyard_page,tape,result.is_ok());
        result"""),(
        """        self.core.cancel_extra_pp(pi)?;""",
        """        let tape=crate::fixture_capture::begin(&mut self.core,self.graveyard_page,112);
        let result=self.core.cancel_extra_pp(pi);
        crate::fixture_capture::end(&mut self.core,self.graveyard_page,tape,result.is_ok());
        result?;"""))
    patch("env/decision.rs", ("        Ok(self.decision.mask)", """        crate::fixture_capture::mask(&self.core,self.graveyard_page,self.decision.mask);
        Ok(self.decision.mask)"""))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--suites", nargs="+", default=SUITES)
    args = parser.parse_args()
    cache = args.cache.expanduser().resolve()
    path = cache / "source"
    if path == REF.resolve() or ROOT in path.parents or REF.resolve() in path.parents:
        raise SystemExit("Use an isolated directory outside both repositories")
    if path.exists() and not (cache / "fixture-source").is_file():
        raise SystemExit("Refusing to overwrite an unmarked source tree")
    cache.mkdir(parents=True, exist_ok=True)
    (cache / "fixture-source").touch()
    instrument(path)
    env = {**os.environ, "CARGO_TARGET_DIR": str(cache/"target"), "CARGO_PROFILE_TEST_DEBUG": "0",
           "CARGO_PROFILE_TEST_OPT_LEVEL": "0", "CARGO_PROFILE_DEV_DEBUG": "0"}
    cmd = ["cargo", "check" if args.check else "test", "--offline", "--locked", "-j", "4"]
    if args.check:
        cmd += ["--lib"]
    else:
        out = args.out.resolve() if args.out else Path(tempfile.mkdtemp(prefix="trace-", dir=cache))
        if out.exists() and list(out.iterdir()):
            raise SystemExit("Use an empty trace directory")
        out.mkdir(parents=True, exist_ok=True)
        env["SWB_FIXTURE_DIR"] = str(out)
        for suite in args.suites:
            cmd += ["--test", suite]
        cmd += ["--", "--test-threads=1"]
        print("Trace directory", out, flush=True)
    subprocess.run(cmd, cwd=path, env=env, check=True)


if __name__ == "__main__":
    main()
