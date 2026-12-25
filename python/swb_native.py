"""Blood native environment with flat NumPy buffers compatible with SWB training."""
from __future__ import annotations
import ctypes as ct
import hashlib
import itertools
import json
from operator import index as _as_int
import os
import re
from pathlib import Path
import numpy as np
from swb_blood import BUILD, BUNDLE_PATH, PACKED, ROOT, LIB, Catalog, _uint, asset

OBS_SIZE, OBS_V3_SIZE, OBS_V4_SIZE = 896, 1024, 1792
ORACLE_OBS_SIZE = ORACLE_V4_SIZE = 256
OBS_VERSION, OBS_V3_VERSION, OBS_V4_VERSION = 2, 3, 4
ACTION_SIZE = 112
V4_VOCAB_MAX_ROWS = 4097
SPELLBOOST_RECIPIENT_VERSION = 1
ATTACK_LIMIT_VERSION = 1
EXTRA_PP_FLAGS_VERSION = 1
PLAYED_COSTS_VERSION = 1
ENTRY_PROGRESS_VERSION = 1

_DEFAULT_MAX_AGENT_STEPS = 2000
_DEFAULT_MAX_GAME_TURNS = 200
_QUERY_LIMITS = 0xFFFFFFFFFFFFFFFF

_header = asset("swb.h").decode()
_size, _battle_size = (int(re.search(rf"sizeof\(swb_{name}\) == (\d+)", _header)[1]) for name in ("Lane", "Battle"))
_span = [ct.c_void_p, ct.c_size_t]
_word = [ct.c_uint64]
LIB.swb_init.argtypes = _span * 2
if hasattr(LIB, "swb_init_custom"):
    LIB.swb_init_custom.argtypes = _span * 2
    LIB.swb_mulligan.argtypes = _span + _word + _span
    LIB.swb_reconfigure.argtypes = _span * 3
LIB.swb_starting.argtypes = _span + _word
LIB.swb_entities.argtypes = _span * 2
LIB.swb_table.argtypes = _span * 2
LIB.swb_info.argtypes = _span * 2
LIB.swb_view.argtypes = _span + _word * 2 + _span
LIB.swb_act.argtypes = _span + _word
if hasattr(LIB, "swb_describe"):
    LIB.swb_describe.argtypes = _span + _word + _span
    LIB.swb_rule_events.argtypes = _span + _word * 2 + _span
    LIB.swb_limits.argtypes = _span + _word * 2 + _span
    LIB.swb_checked_command.argtypes = _span * 2
if hasattr(LIB, "swb_decision"):
    LIB.swb_decision.argtypes = _span * 2
if hasattr(LIB, "swb_live_position"):
    LIB.swb_live_position.argtypes = _span * 3
    LIB.swb_scenario.argtypes = _span * 3
    LIB.swb_live_view.argtypes = _span + _word * 2 + _span * 2
    PUBLIC_LIVE_VERSION = 1
if hasattr(LIB, "swb_m1_prepare"):
    LIB.swb_m1_sizes.argtypes = _word * 3 + _span
    LIB.swb_m1_prepare.argtypes = _span * 14
    LIB.swb_m1_step.argtypes = _span * 11
    LIB.swb_m1_finish.argtypes = _span * 7
    ARCH_FORMAT_VERSION = 1
    M1_FINALIST_VERSION = 1
if hasattr(LIB, "swb_determinize"):
    LIB.swb_determinize.argtypes = _span + _word + _span * 2 + _word * 2 + _span
if hasattr(LIB, "swb_lethal_lane"):
    LIB.swb_lethal_lane.argtypes = _span + _word + _span * 2
if hasattr(LIB, "swb_teacher"):
    LIB.swb_teacher.argtypes = _span * 7 + _word + _span * 2
    LIB.swb_public_key.argtypes = _span + _word + _span
    LIB.swb_line_keys.argtypes = _span * 3
    LIB.swb_set_evaluator.argtypes = _word
LIB.swb_events.argtypes = _span + _word + _span
LIB.swb_plan.argtypes = _span * 2 + _word * 2 + _span
LIB.swb_overlay.argtypes = _span * 2
LIB.swb_batch.argtypes = _span + _word + _span * 7
if hasattr(LIB, "swb_batch_rl"):
    LIB.swb_batch_rl.argtypes = LIB.swb_batch.argtypes + _word + _span

_TRAP_CODE = LIB.blood_last_trap_code
_TRAP_MSG = LIB.blood_last_trap_msg
_SWB_BATCH = LIB.swb_batch
_SWB_BATCH_RL = getattr(LIB, "swb_batch_rl", None)
_SWB_INFO = LIB.swb_info
_SWB_ACT = LIB.swb_act
_SWB_VIEW = LIB.swb_view
_SWB_LIMITS = getattr(LIB, "swb_limits", None)
_SWB_DECISION = getattr(LIB, "swb_decision", None)
_SWB_OVERLAY = LIB.swb_overlay

_DTYPE_U8 = np.dtype(np.uint8)
_DTYPE_I64 = np.dtype(np.int64)
_DTYPE_F32 = np.dtype(np.float32)
_EMPTY_U8 = np.empty(0, _DTYPE_U8)
_EMPTY_I64 = np.empty(0, _DTYPE_I64)
_EMPTY_F32 = np.empty(0, _DTYPE_F32)
_EMPTY_U8_PTR = _EMPTY_U8.__array_interface__["data"][0]
_EMPTY_I64_PTR = _EMPTY_I64.__array_interface__["data"][0]
_EMPTY_F32_PTR = _EMPTY_F32.__array_interface__["data"][0]


def _load_fast_lib():
    if os.environ.get("SWB_NO_FAST") == "1":
        return None
    candidates = []
    override = os.environ.get("SWB_FAST_LIB")
    if override:
        candidates.append(Path(override))
    fast = "swb_fast.dll" if os.name == "nt" else "libswb_fast.so"
    candidates.extend((BUILD / fast, ROOT / "python" / fast))
    if PACKED:
        candidates = [Path(PACKED[2])]
    for path in candidates:
        if path.is_file():
            lib = ct.CDLL(str(path))
            lib.swb_fast_pool_create.argtypes = [ct.c_void_p, ct.c_size_t, ct.c_size_t]
            lib.swb_fast_pool_create.restype = ct.c_void_p
            lib.swb_fast_pool_destroy.argtypes = [ct.c_void_p]
            lib.swb_fast_pool_destroy.restype = None
            lib.swb_fast_pool_last_error.argtypes = [ct.c_void_p]
            lib.swb_fast_pool_last_error.restype = ct.c_char_p
            lib.swb_fast_batch_rl.argtypes = [
                ct.c_void_p, ct.c_void_p, ct.c_size_t, ct.c_uint64,
                ct.c_size_t, ct.c_size_t,
                ct.c_void_p, ct.c_size_t,
                ct.c_void_p, ct.c_void_p, ct.c_void_p,
                ct.c_void_p, ct.c_void_p, ct.c_void_p,
                ct.c_uint64, ct.c_void_p, ct.c_size_t,
            ]
            lib.swb_fast_batch_rl.restype = ct.c_int32
            return lib
    return None


_FAST = _load_fast_lib()
_FAST_BATCH_RL = _FAST.swb_fast_batch_rl if _FAST is not None else None
_FAST_LAST_ERROR = _FAST.swb_fast_pool_last_error if _FAST is not None else None
_FAST_DESTROY = _FAST.swb_fast_pool_destroy if _FAST is not None else None

_table = None
_sha = None
_schema_json = None
_schema_sha = None
_vocab_json = None
_index_rows = json.loads(asset("supported.json"))
_index = _index_rows
_allowed = frozenset(x["id"] for x in _index_rows)
_pools = {leader: np.array([x["id"] for x in _index_rows if x["collectible"] and
                           x["class_id"] in (0,leader)],np.uint64) for leader in range(1,8)}


def load_bundle(path):
    global _table, _sha, _vocab_json
    raw = Path(path).read_bytes()
    if raw != asset("bundle.json"):
        raise ValueError("Bundle differs from compiled rules")
    _table = Catalog()
    _sha = hashlib.sha256(raw).hexdigest()
    entries = [[i, c["card_id"]] for i, c in enumerate(_table.cards, 2)]
    digest = hashlib.sha256(json.dumps(entries, separators=(",", ":")).encode()).hexdigest()
    _vocab_json = json.dumps(dict(pad=0, unk=1, card_offset=2, max_rows=4097, max_token=4096,
                                  count=len(entries), entries=entries, vocab_sha256=digest),
                             sort_keys=True, separators=(",", ":"))
    b = json.loads(raw)
    return len(b["cards"]), len(b["rules"]), b["rules_sha256"]


def loaded_bundle_sha256():
    if not _sha:
        raise RuntimeError("call load_bundle first")
    return _sha


def version():
    return "2.2.0+blood"


def obs_version():
    return OBS_VERSION


def action_size():
    return ACTION_SIZE


def obs_v4_schema_json():
    global _schema_json
    if _schema_json is None:
        _schema_json = asset("schema_v4.json").decode()
    return _schema_json


def obs_v4_schema_sha256():
    global _schema_sha
    if _schema_sha is None:
        _schema_sha = hashlib.sha256(obs_v4_schema_json().encode("utf8")).hexdigest()
    return _schema_sha


def obs_v4_vocab_json():
    if _vocab_json is None:
        raise RuntimeError("call load_bundle first")
    return _vocab_json


def _check_status(fn, status):
    if _TRAP_CODE():
        raise RuntimeError(_TRAP_MSG())
    if status != 1:
        raise ValueError(f"{fn.__name__} rejected its input")


def _invoke(fn, *args):
    wire = []
    for arg in args:
        if isinstance(arg, np.ndarray):
            wire.extend((arg.__array_interface__["data"][0], len(arg)))
        else:
            wire.append(_uint(arg))
    _check_status(fn, fn(*wire))


def _apply_default_limits(state):
    n = len(state)
    if n and _SWB_LIMITS is not None:
        flags = np.empty(n, _DTYPE_U8)
        _check_status(
            _SWB_LIMITS,
            _SWB_LIMITS(state.__array_interface__["data"][0], n,
                        _DEFAULT_MAX_AGENT_STEPS, _DEFAULT_MAX_GAME_TURNS,
                        flags.__array_interface__["data"][0], n),
        )


def _deck_rows(pairs, seeds, *, allow_partial=False):
    if _table is None:
        raise RuntimeError("call load_bundle first")
    if len(pairs) != len(seeds):
        raise ValueError("pairs and seeds must have equal length")
    partial = allow_partial and any(len(a) != 40 or len(b) != 40 for a, _, b, _ in pairs)
    if partial and not hasattr(LIB, "swb_init_custom"):
        raise RuntimeError("partial decks require a build with swb_init_custom")
    rows = np.zeros((len(pairs), 85 if partial else 83), np.uint64)
    for row, (first, ca, second, cb), seed in zip(rows, pairs, seeds):
        if partial:
            if not 4 <= len(first) <= 40 or not 4 <= len(second) <= 40:
                raise ValueError("custom deck sizes must be in [4, 40]")
            row[83:] = len(first), len(second)
        elif len(first) != 40 or len(second) != 40:
            raise ValueError("requires two 40-card decks")
        if not 0 <= ca <= 7 or not 0 <= cb <= 7:
            raise ValueError("invalid class")
        row[:len(first)], row[40:40+len(second)] = first, second
        row[80:83] = ca, cb, _uint(int(seed))
    absent = set(np.unique(rows[:, :80]).tolist()) - _allowed
    if partial:
        absent.discard(0)  # Native validation still rejects zero inside the active deck.
    if absent:
        raise NotImplementedError(f"Unsupported card ids: {sorted(absent)}")
    return rows


def _init_rows(state, rows):
    _invoke(LIB.swb_init_custom if rows.shape[1] == 85 else LIB.swb_init, state, rows.ravel())
    _apply_default_limits(state)


def _create(pairs, seeds, validate=True):
    rows = _deck_rows(pairs, seeds, allow_partial=not validate)
    if validate:
        decks = [(c, d) for a, ca, b, cb in pairs for c, d in ((ca, a), (cb, b))]
        if not all(_table.validate(decks)):
            raise ValueError("invalid constructed deck")
    state = np.zeros((len(pairs), _size // 8), np.uint64)
    _init_rows(state, rows)
    return state, rows


def _info(state):
    result = np.empty(len(state)*9, np.uint64)
    _invoke(LIB.swb_info, state, result)
    return result.reshape(-1, 9)


class ObsV4Unknown:
    _fields = {"hand_unknown":(2,9), "board_unknown":(11,10), "emblem_unknown":(21,10),
               "faith_unknown":(31,8), "action_unknown":(39,112)}

    def __init__(self, format_id=0, global_unknown=0):
        self._raw = np.zeros(151,np.uint8)
        self.format_id = format_id
        self.global_unknown = global_unknown

    def __setattr__(self,key,value):
        if key in self._fields:
            off,n = self._fields[key]
            data = bytes(value)
            if len(data)!=n:
                raise ValueError(f"{key} must have length {n}")
            self._raw[off:off+n] = np.frombuffer(data,np.uint8)
        elif key in ("format_id","global_unknown"):
            v = _as_int(value)
            if not 0 <= v <= 255:
                raise OverflowError(f"{key} must be in 0..255, got {v}")
            self._raw[int(key=="global_unknown")] = v
        else:
            object.__setattr__(self,key,value)

    @property
    def format_id(self):
        return int(self._raw[0])

    @property
    def global_unknown(self):
        return int(self._raw[1])


def _unknown_field(off, n):
    return property(lambda self: self._raw[off:off+n].tobytes())


for _key, _place in ObsV4Unknown._fields.items():
    setattr(ObsV4Unknown, _key, _unknown_field(*_place))


def _overlay(unknown,obs,format_id=0):
    if not isinstance(unknown,ObsV4Unknown):
        raise TypeError("expected ObsV4Unknown")
    wire = unknown._raw.copy()
    if not wire[0]:
        wire[0]=format_id
    _invoke(LIB.swb_overlay,wire,obs)


_DECISIONS = itertools.count(1)
_position = None


def _position_bytes():
    """Which bytes of a lane describe the position. Padding is not
    initialized, and event logs and the cached action mask are not state."""
    global _position
    if _position is None:
        skipped = {"swb_Battle": {"tape", "trace"}, "swb_Lane": {"offered_lo", "offered_hi", "prepared"}}
        plain = {f"{sign}int{8*n}_t": (np.ones(n, bool), n) for n in (1, 2, 4, 8) for sign in ("", "u")}
        for name, body in re.findall(r"typedef struct (\w+) \{(.*?)\}", _header, re.S):
            parts, end, align = [], 0, 1
            for kind, field, count in re.findall(r"(\w+) (\w+)(?:\[(\d+)\])?;", body):
                mask, unit = plain[kind]
                mask = np.tile(mask, int(count or 1))
                gap = -end % unit
                parts += [np.zeros(gap, bool), mask & (field not in skipped.get(name, ()))]
                end += gap + len(mask)
                align = max(align, unit)
            plain[name] = np.concatenate([*parts, np.zeros(-end % align, bool)]), align
        mask = plain["swb_Lane"][0]
        if len(mask) != _size:
            raise RuntimeError("swb.h does not describe this library")
        _position = mask
    return _position


class Game:
    _unknown = None
    _first = None
    _record = False
    _seq = 0
    _events = ()
    # Continuity of the teacher's caches only, not part of the position. An
    # identity is issued the first time a teacher looks at a decision.
    _decision = None
    _previous = None

    def _decision_id(self):
        if self._decision is None:
            self._decision = next(_DECISIONS)
        return self._decision

    def _moved(self, action=None):
        known = self._decision is not None and action is not None
        self._previous = (self._decision, action) if known else None
        self._decision = None

    def _setup_buffers(self):
        self._state_ptr = self._state.__array_interface__["data"][0]
        self._info_buf = np.empty(9, np.uint64)
        self._info_ptr = self._info_buf.__array_interface__["data"][0]
        self._flags_buf = np.empty(1, _DTYPE_U8)
        self._flags_ptr = self._flags_buf.__array_interface__["data"][0]
        self._decision_buf = np.empty(4, np.uint64)
        self._decision_ptr = self._decision_buf.__array_interface__["data"][0]
        self._obs_buf = np.empty(OBS_V4_SIZE, _DTYPE_U8)
        self._obs_ptr = self._obs_buf.__array_interface__["data"][0]
        self._event_buf = np.empty(257, np.uint64)
        self._event_ptr = self._event_buf.__array_interface__["data"][0]

    def _read_info(self):
        _check_status(_SWB_INFO, _SWB_INFO(self._state_ptr, 1, self._info_ptr, 9))
        return self._info_buf

    def _collect(self):
        from event_tape import decode
        _check_status(LIB.swb_events, LIB.swb_events(self._state_ptr, 1, int(self._record), self._event_ptr, 257))
        if self._event_buf[0]:
            rows = list(decode(self._event_buf, self._seq))
            self._seq += len(rows)
            self._events.extend(rows)

    def set_record_events(self,enabled):
        self._record = bool(enabled)
        if not self._record:
            self._events = []
        if isinstance(self._events,tuple):
            self._events = []
        self._collect()

    def drain_events(self):
        events, self._events = self._events, []
        return json.dumps(events, separators=(",",":"))

    def __init__(self, deck_a, class_a, deck_b, class_b, seed):
        self._state, self._rows = _create([(deck_a, class_a, deck_b, class_b)], [seed])
        self._setup_buffers()

    @classmethod
    def from_custom_decks(cls, deck_a, class_a, deck_b, class_b, seed):
        g = cls.__new__(cls)
        g._state, g._rows = _create([(deck_a, class_a, deck_b, class_b)], [seed], False)
        g._setup_buffers()
        return g

    def reset(self, seed):
        self._rows[0, 82] = _uint(int(seed))
        _init_rows(self._state, self._rows)
        if self._first is not None:
            _invoke(LIB.swb_starting,self._state,self._first)
            _apply_default_limits(self._state)
        self._events = []
        self._seq = 0
        self._moved()
        if self._record:
            self._collect()

    def resolve_mulligan_choice(self, player_index, option_id):
        if not hasattr(LIB, "swb_mulligan"):
            raise RuntimeError("direct choices require a build with swb_mulligan")
        if not isinstance(option_id, str) or not option_id.isascii():
            raise ValueError("expected an ASCII mulligan token")
        token = np.frombuffer(option_id.encode("ascii"), dtype=np.uint8)
        _invoke(LIB.swb_mulligan, self._state, player_index, token)
        self._moved()
        if self._record:
            self._collect()

    def step(self, action):
        act = _as_int(action)
        if not 0 <= act < 112:
            raise ValueError("invalid action")
        seat = int(self._read_info()[0])
        _check_status(_SWB_ACT, _SWB_ACT(self._state_ptr, 1, act))
        self._moved(act)
        if self._record:
            self._collect()
        w = int(self._read_info()[2])
        if w != 2:
            return (1.0 if w == seat else -1.0, True, False)
        return (0.0, False, self.truncated)

    def clone_game(self):
        g = Game.__new__(Game)
        g._state, g._rows = self._state.copy(), self._rows.copy()
        g._setup_buffers()
        g._record, g._events, g._seq = self._record, list(self._events), self._seq
        if self._unknown is not None:
            u = ObsV4Unknown()
            u._raw[:] = self._unknown._raw
            g._unknown = u
        else:
            g._unknown = None
        g._first = self._first
        g._decision, g._previous = self._decision, self._previous
        return g

    @property
    def turn(self):
        return int(self._read_info()[1])

    @property
    def winner(self):
        w = int(self._read_info()[2])
        return None if w == 2 else w

    @property
    def terminated(self):
        return int(self._read_info()[2]) != 2

    @property
    def truncated(self):
        if _SWB_LIMITS is None:
            return False
        _check_status(_SWB_LIMITS, _SWB_LIMITS(self._state_ptr, 1, _QUERY_LIMITS, 0, self._flags_ptr, 1))
        return bool(self._flags_buf[0] & 1)

    @property
    def decision_player(self):
        return int(self._read_info()[0])

    @property
    def agent_steps(self):
        return int(self._read_info()[3])

    @property
    def ensure_fixes(self):
        if _SWB_DECISION is None:
            return 0
        _check_status(_SWB_DECISION, _SWB_DECISION(self._state_ptr, 1, self._decision_ptr, 4))
        return int(self._decision_buf[2])

    def can_cancel_extra_pp(self):
        return bool(self._read_info()[6])

    def cancel_extra_pp(self):
        _check_status(_SWB_ACT, _SWB_ACT(self._state_ptr, 1, 112))
        self._moved()
        if self._record:
            self._collect()

    def _view(self, kind, length, perspective):
        if perspective is None:
            who = int(self._read_info()[0])
        else:
            who = _as_int(perspective)
            if who != 0 and who != 1:
                raise ValueError(f"perspective must be 0 or 1, got {who}")
        _check_status(_SWB_VIEW, _SWB_VIEW(self._state_ptr, 1, who, kind, self._obs_ptr, length))
        return self._obs_buf[:length].tobytes()

    def search_worlds(self, *, seed=7, worlds=8, horizon=3):
        """Mean public heuristic scores per legal action. No critic input."""
        if not 1<=worlds<=1024 or not 1<=horizon<=12:
            raise ValueError("worlds must be 1..1024 and horizon 1..12")
        if self.agent_steps<2 or self.terminated:
            raise ValueError("requires an active post-mulligan position")
        opponent = 1-self.decision_player
        pool = _pools[int(self._rows[0,80+opponent])]
        if len(pool)*3 < 40:
            raise ValueError("insufficient public class pool")
        values = np.zeros(worlds*112,np.float32)
        _invoke(LIB.swb_plan,self._state,pool,seed,horizon,values)
        means = values.reshape(worlds,112).mean(0,dtype=np.float64)
        return {a:float(means[a]) for a in self.legal_actions()}

    def fingerprint(self):
        """Privileged replay check: table state plus a digest of the full position.

        Stable for equal action histories of the same build. Never use it as
        policy input.
        """
        row = np.empty(97, np.uint64)
        _invoke(LIB.swb_table, self._state, row)
        row = row.tolist()
        players = []
        for s in range(2):
            p = row[3+47*s:50+47*s]
            board = []
            for j in range(0, 25, 5):
                entity, card, amulet, earth, clues = p[2+j:7+j]
                if card:
                    item = dict(zone_type="Amulet" if amulet else "Unit", definition=card, entity_id=entity)
                    if amulet:
                        item["earth_sigil_count"] = earth
                        if clues:
                            item["clue_count"] = clues
                    board.append(item)
            player = dict(extra_pp_active_turn=row[0] if p[1] else None, board=board,
                          faiths=[[_FAITH_NAMES[p[k]], p[k+1], p[k+2], s, 1 + (k-27)//4, p[k+3]]
                                  for k in range(27, 47, 4) if p[k]])
            if p[0]:
                player["extra_pp_pending"] = True
            players.append(player)
        state = dict(turn=row[0], winner=self.winner, decision_player=self.decision_player, players=players)
        lane = np.frombuffer(self._state.tobytes(), np.uint8)
        internals = dict(lane_sha256=hashlib.sha256(lane[_position_bytes()].tobytes()).hexdigest())
        if self._unknown is not None:
            internals["v4_unknown"] = self._unknown._raw.tolist()
        return json.dumps(dict(state=state, internals=internals), sort_keys=True, separators=(",", ":"))

    def mask(self):
        return self._view(0, 112, 0)

    def legal_actions(self):
        return [i for i, flag in enumerate(self.mask()) if flag]

    def observation(self, perspective=None):
        return self._view(2, 896, perspective)

    def observation_v3(self, perspective=None):
        return self._view(3, 1024, perspective)

    def set_obs_v4_unknown(self,unknown=None):
        if unknown is None:
            self._unknown = None
            return
        if not isinstance(unknown,ObsV4Unknown):
            raise TypeError("expected ObsV4Unknown")
        self._unknown = ObsV4Unknown()
        self._unknown._raw[:] = unknown._raw

    def observation_v4(self, perspective=None, unknown=None):
        overlay = self._unknown if unknown is None else unknown
        if overlay is None:
            return self._view(4, 1792, perspective)
        if not isinstance(overlay, ObsV4Unknown):
            raise TypeError("expected ObsV4Unknown")
        if perspective is None:
            who = int(self._read_info()[0])
        else:
            who = _as_int(perspective)
            if who != 0 and who != 1:
                raise ValueError(f"perspective must be 0 or 1, got {who}")
        _check_status(_SWB_VIEW, _SWB_VIEW(self._state_ptr, 1, who, 4, self._obs_ptr, 1792))
        _check_status(_SWB_OVERLAY, _SWB_OVERLAY(overlay._raw.__array_interface__["data"][0], 151,
                                                 self._obs_ptr, 1792))
        return self._obs_buf.tobytes()

    def observation_oracle(self, perspective=None):
        return self._view(5, 256, perspective)

    def observation_oracle_v4(self, perspective=None, include_top_deck=False):
        return self._view(7 if include_top_deck else 6, 256, perspective)


def _ptr_checked(buf, n, dtype, writable=True):
    if type(buf) is not np.ndarray and not isinstance(buf, np.ndarray):
        raise ValueError(f"expected contiguous {dtype}[{n}]")
    if (buf.ndim != 1 or buf.shape[0] != n or buf.dtype != dtype or
            not buf.flags.c_contiguous or not buf.flags.aligned or
            (writable and not buf.flags.writeable)):
        raise ValueError(f"expected contiguous {dtype}[{n}]")
    return buf.__array_interface__["data"][0]


class BatchEnv:
    obs_size = OBS_SIZE
    obs_v3_size = OBS_V3_SIZE
    oracle_obs_size = ORACLE_OBS_SIZE
    obs_v4_size = OBS_V4_SIZE
    oracle_v4_size = ORACLE_V4_SIZE

    def __init__(self, pairs, seeds, threads=8):
        from concurrent.futures import ThreadPoolExecutor
        from threading import RLock
        t = _as_int(threads)
        if t < 0:
            raise OverflowError("threads must be non-negative")
        self._state, self._rows = _create(pairs, seeds)
        self._n = len(self._state)
        self._state_ptr = self._state.__array_interface__["data"][0]
        self._info_buf = np.empty((self._n, 9), np.uint64)
        self._info_ptr = self._info_buf.__array_interface__["data"][0]
        self._flags_buf = np.empty(self._n, _DTYPE_U8)
        self._flags_ptr = self._flags_buf.__array_interface__["data"][0]
        self._dummy_seats = np.empty(self._n, _DTYPE_U8)
        self._overlay_scratch = np.empty(151, _DTYPE_U8)
        self._overlay_ptr = self._overlay_scratch.__array_interface__["data"][0]
        self._lock = RLock()
        self._threads = min(self._n, max(1, t))
        self._fast_pool = None
        if _FAST is not None and self._n > 0:
            handle = _FAST.swb_fast_pool_create(ct.c_void_p(LIB._handle), _size, self._threads)
            if handle:
                self._fast_pool = handle
        self._pool = (
            None if (self._fast_pool is not None or self._threads <= 1)
            else ThreadPoolExecutor(self._threads)
        )

    def __del__(self):
        pool = getattr(self, "_fast_pool", None)
        if pool is not None and _FAST_DESTROY is not None:
            self._fast_pool = None
            _FAST_DESTROY(pool)

    @property
    def threads(self):
        return self._threads

    def __len__(self):
        return self._n

    def reconfigure_slots(self, indices, pairs, seeds):
        slots = [_as_int(i) for i in indices]
        if len(slots) != len(pairs) or len(slots) != len(seeds) or any(not 0 <= i < self._n for i in slots):
            raise ValueError("invalid indices")
        if not hasattr(LIB, "swb_reconfigure"):
            if len(set(slots)) != len(slots):
                raise ValueError("duplicate slot")
            state, rows = _create(pairs, seeds)
            with self._lock:
                self._state[slots], self._rows[slots] = state, rows
            return
        rows = _deck_rows(pairs, seeds)
        with self._lock:
            _invoke(LIB.swb_reconfigure, self._state, np.asarray(slots, np.uint64), rows.ravel())
            self._rows[slots] = rows
            if _SWB_LIMITS is not None and slots:
                for i in slots:
                    _check_status(
                        _SWB_LIMITS,
                        _SWB_LIMITS(self._state_ptr + i * _size, 1,
                                    _DEFAULT_MAX_AGENT_STEPS, _DEFAULT_MAX_GAME_TURNS,
                                    self._flags_ptr, 1),
                    )

    def _run(self, width, start, end, obs, oracle, mask, seats, updates=None, format_id=0, unknown=None, anti_loop=False):
        n_total = self._n
        end = n_total if end is None else end
        if not 0 <= start <= end <= n_total:
            raise ValueError("invalid slot range")
        if unknown is not None and not isinstance(unknown, ObsV4Unknown):
            raise TypeError("expected ObsV4Unknown")
        fid = _as_int(format_id)
        if not 0 <= fid <= 255:
            raise ValueError("invalid format_id")
        n = end - start
        oracle_width = 0 if width == 896 else 256
        if updates is not None:
            actions, rewards, done = updates
            m = n
            a_ptr = _ptr_checked(actions, m, _DTYPE_I64, writable=False)
            r_ptr = _ptr_checked(rewards, m, _DTYPE_F32)
            d_ptr = _ptr_checked(done, m, _DTYPE_U8)
        else:
            m = 0
            a_ptr, r_ptr, d_ptr = _EMPTY_I64_PTR, _EMPTY_F32_PTR, _EMPTY_U8_PTR
        o_ptr = _ptr_checked(obs, n * width, _DTYPE_U8)
        if oracle_width:
            or_ptr = _ptr_checked(oracle, n * oracle_width, _DTYPE_U8)
        elif oracle is None:
            or_ptr = _EMPTY_U8_PTR
        else:
            or_ptr = _ptr_checked(oracle, 0, _DTYPE_U8)
        m_ptr = _ptr_checked(mask, n * 112, _DTYPE_U8)
        s_ptr = _ptr_checked(seats, n, _DTYPE_U8)
        if not n:
            return
        spans = [(o_ptr, o_ptr + n * width), (m_ptr, m_ptr + n * 112), (s_ptr, s_ptr + n)]
        if oracle_width:
            spans.append((or_ptr, or_ptr + n * oracle_width))
        if m:
            spans.append((a_ptr, a_ptr + m * 8))
            spans.append((r_ptr, r_ptr + m * 4))
            spans.append((d_ptr, d_ptr + m))
        spans.sort()
        for i in range(len(spans) - 1):
            if spans[i][1] > spans[i + 1][0]:
                raise ValueError("buffers overlap")

        batch_fn = _SWB_BATCH_RL
        anti_flag = 1 if anti_loop else 0
        state_base = self._state_ptr + start * _size

        with self._lock:
            if width == 1792 and (unknown is not None or fid):
                if unknown is None:
                    self._overlay_scratch.fill(0)
                    self._overlay_scratch[0] = fid
                    ov_ptr, ov_len = self._overlay_ptr, 151
                elif unknown._raw[0] or not fid:
                    ov_ptr, ov_len = unknown._raw.__array_interface__["data"][0], 151
                else:
                    self._overlay_scratch[:] = unknown._raw
                    self._overlay_scratch[0] = fid
                    ov_ptr, ov_len = self._overlay_ptr, 151
            else:
                ov_ptr, ov_len = _EMPTY_U8_PTR, 0

            if self._fast_pool is not None:
                rc = _FAST_BATCH_RL(
                    self._fast_pool, state_base, n, n_total,
                    width, oracle_width,
                    a_ptr, m, o_ptr, or_ptr, m_ptr,
                    r_ptr, d_ptr, s_ptr,
                    anti_flag, ov_ptr, ov_len,
                )
                if rc != 0:
                    msg = _FAST_LAST_ERROR(self._fast_pool)
                    text = msg.decode("utf8", "replace") if msg else "swb_batch_rl failed"
                    if rc == 2:
                        raise RuntimeError(text)
                    raise ValueError(text)
            elif self._pool is None or n < 512:
                st = batch_fn(state_base, n, n_total,
                              a_ptr, m, o_ptr, n * width, or_ptr, n * oracle_width,
                              m_ptr, n * 112, r_ptr, m, d_ptr, m, s_ptr, n,
                              anti_flag, ov_ptr, ov_len)
                _check_status(batch_fn, st)
            else:
                workers = min(self._threads, n // 256)

                def run(lo, hi):
                    cnt = hi - lo
                    mc = cnt if m else 0
                    st = batch_fn(
                        state_base + lo * _size, cnt, n_total,
                        a_ptr + lo * 8 if m else _EMPTY_I64_PTR, mc,
                        o_ptr + lo * width, cnt * width,
                        or_ptr + lo * oracle_width if oracle_width else _EMPTY_U8_PTR, cnt * oracle_width,
                        m_ptr + lo * 112, cnt * 112,
                        r_ptr + lo * 4 if m else _EMPTY_F32_PTR, mc,
                        d_ptr + lo if m else _EMPTY_U8_PTR, mc,
                        s_ptr + lo, cnt,
                        anti_flag, ov_ptr, ov_len,
                    )
                    _check_status(batch_fn, st)

                jobs = [self._pool.submit(run, n * i // workers, n * (i + 1) // workers) for i in range(workers)]
                for job in jobs:
                    job.result()

    def reset_rl_into(self, obs_v3, oracle, mask, decision_player, start=0, end=None, anti_loop=True):
        self._run(1024,start,end,obs_v3,oracle,mask,decision_player,anti_loop=anti_loop)

    def step_rl_into(self, actions, obs_v3, oracle, mask, reward, done, decision_player,
                     start=0, end=None, anti_loop=True):
        self._run(1024,start,end,obs_v3,oracle,mask,decision_player,(actions,reward,done),anti_loop=anti_loop)

    def reset_rl_v4_into(self, obs_v4, oracle_v4, mask, decision_player, start=0, end=None,
                         anti_loop=True, format_id=0, unknown=None):
        self._run(1792,start,end,obs_v4,oracle_v4,mask,decision_player,None,format_id,unknown,anti_loop)

    def step_rl_v4_into(self, actions, obs_v4, oracle_v4, mask, reward, done, decision_player,
                        start=0, end=None, anti_loop=True, format_id=0, unknown=None):
        self._run(1792,start,end,obs_v4,oracle_v4,mask,decision_player,(actions,reward,done),format_id,unknown,anti_loop)

    def reset_into(self, obs, mask):
        self._run(896,0,None,obs,None,mask,self._dummy_seats)

    def reset(self):
        out = [np.empty(self._n*w,np.uint8) for w in (896,112)]
        self.reset_into(*out)
        return tuple(out)

    def step_into(self, actions, obs, mask, reward, done, decision_player):
        self._run(896,0,None,obs,None,mask,decision_player,(actions,reward,done))

    def step(self, actions):
        out = [np.empty(self._n*w,np.float32 if i==2 else np.uint8) for i,w in enumerate((896,112,1,1,1))]
        self.step_into(actions,*out)
        return tuple(out)

    def game(self, i):
        idx = _as_int(i)
        if not 0 <= idx < self._n:
            raise ValueError("index out of range")
        g = Game.__new__(Game)
        with self._lock:
            _check_status(_SWB_INFO, _SWB_INFO(self._state_ptr + idx * _size, 1, self._info_ptr, 9))
            if int(self._info_buf[0, 5]) == 3:
                raise RuntimeError("Batch row requires reset")
            g._state = self._state[idx:idx+1].copy()
            g._rows = self._rows[idx:idx+1].copy()
        g._setup_buffers()
        return g

    def _refresh_info(self):
        if self._n:
            _check_status(_SWB_INFO, _SWB_INFO(self._state_ptr, self._n, self._info_ptr, self._n * 9))
        return self._info_buf

    def terminal_turns(self):
        if not self._n:
            return []
        with self._lock:
            return [t or None for t in self._refresh_info()[:, 8].tolist()]

    def errors(self):
        if not self._n:
            return b""
        with self._lock:
            return self._refresh_info()[:, 5].astype(_DTYPE_U8).tobytes()

    def episodes(self):
        if not self._n:
            return []
        with self._lock:
            return self._refresh_info()[:, 4].tolist()

    def truncations(self):
        if not self._n:
            return []
        with self._lock:
            _check_status(_SWB_LIMITS, _SWB_LIMITS(self._state_ptr, self._n, _QUERY_LIMITS, 0, self._flags_ptr, self._n))
            return (self._flags_buf & 2 != 0).tolist()



def new_game(deck_a,class_a,deck_b,class_b,seed,first):
    if first not in (0,1):
        raise ValueError("first must be 0 or 1")
    g=Game(deck_a,class_a,deck_b,class_b,seed)
    g._first=first
    _invoke(LIB.swb_starting,g._state,first)
    _apply_default_limits(g._state)
    return g


def _load_public_game(fn_name: str, spec_json: str) -> Game:
    if _table is None:
        raise RuntimeError("call swb_core.load_bundle(path) first")
    fn = getattr(LIB, fn_name, None)
    if fn is None:
        raise NotImplementedError(f"build lacks {fn_name} (requires Wave 2 stage-integrator build)")
    if not isinstance(spec_json, str):
        raise TypeError("spec_json must be str")
    raw = spec_json.encode("utf8")
    if not raw:
        raise ValueError("empty JSON spec")
    spec_buf = np.frombuffer(raw, dtype=_DTYPE_U8)
    state = np.zeros((1, _size // 8), np.uint64)
    meta = np.zeros(84, np.uint64)
    _invoke(fn, state, spec_buf, meta)
    g = Game.__new__(Game)
    g._state = state
    g._rows = meta[:83].reshape(1, 83).copy()
    g._first = int(meta[83]) if meta[83] in (0, 1) else None
    g._setup_buffers()
    _apply_default_limits(g._state)
    return g


def scenario(spec_json: str) -> Game:
    """Build a probe position from a JSON ScenarioSpec (Wave 2 C ABI)."""
    return _load_public_game("swb_scenario", spec_json)


def live_position(spec_json: str) -> Game:
    """Build a live position from a JSON LiveSpec (Wave 2 C ABI)."""
    return _load_public_game("swb_live_position", spec_json)


def live_view(game: Game, viewer: int, seed: int = 0) -> str:
    """Project what ``viewer`` sees of ``game`` as canonical LiveSpec JSON."""
    if not hasattr(LIB, "swb_live_view"):
        raise NotImplementedError("build lacks swb_live_view (requires Wave 2 stage-integrator build)")
    v = _as_int(viewer)
    if v != 0 and v != 1:
        raise ValueError(f"viewer must be 0 or 1, got {v}")
    s = _uint(_as_int(seed))
    length = np.zeros(1, np.uint64)
    out = np.empty(16384, _DTYPE_U8)
    _invoke(LIB.swb_live_view, game._state, v, s, out, length)
    needed = int(length[0])
    if needed > out.shape[0]:
        out = np.empty(needed, _DTYPE_U8)
        _invoke(LIB.swb_live_view, game._state, v, s, out, length)
    return out[:needed].tobytes().decode("utf8")


_RUNTIME = "疾驰 突进 守护 必杀 潜行 吸血 屏障 威慑 灵气".split()
_ALIASES = {"毁灭":"必杀","虹吸":"吸血","无敌":"灵气","光纹":"灵气","光紋":"灵气","障壁":"屏障",
            "魔力增幅时":"魔力增幅","唤灵":"死灵术","解放奥义":"奥义","启动":"策动","吟唱":"倒数"}


def _read_card(view, offset):
    idx = int.from_bytes(view[offset:offset+2],"little")
    return None if idx<2 else _table.cards[idx-2]


def summary(game):
    """Privileged debugging snapshot. Includes both real hands."""
    players=[]
    for seat in (0,1):
        v=game._view(4,1792,seat)
        hand=[_read_card(v,92+10*j)["card_id"] for j in range(v[21])]
        board=[]
        for j in range(272,352,16):
            c=_read_card(v,j)
            if c is None:
                break
            if v[j+14] in (2,3,5):
                board.append(dict(kind="amulet", card=c["card_id"]))
                continue
            kw = set() if v[j+8] & 1 else {_ALIASES.get(k,k) for k in c["keywords"]}.difference(_RUNTIME)
            rt=int.from_bytes(v[j+5:j+7],"little")
            kw.update(k for b,k in enumerate(_RUNTIME) if rt & (1<<b))
            board.append(dict(kind="unit",card=c["card_id"],atk=v[j+2],hp=v[j+3],
                              kw=sorted(kw),evolved=bool(v[j+7]&4),super_evolved=bool(v[j+7]&8),
                              barrier=v[j+12]>>4))
        players.append(dict(hp=v[8],pp=v[12],max_pp=v[13],evo=v[15],super_evo=v[16],
                            deck=v[19],hand=hand,board=board))
    return dict(turn=game.turn,active=game.decision_player,decision_player=game.decision_player,
                winner=game.winner,terminated=game.terminated,players=players)


_symbols = json.loads(asset("bytecode.json"))
_card_names = {r["card_id"]:r["name"] for r in json.loads(asset("bundle.json"))["cards"]}
_FAITH_NAMES = ("", "ancient_eldsword", "ancient_heavenspear", "ancient_tome", "eld_crystals",
                "sham_nacha_entwining_faith")
_kind_names = ("generic", "board", "hand", "mode", "confirm", "graveyard", "fusion")
_zone_names = (None, "board", "hand", "leader", "graveyard")


def _describe_choice(row):
    (me, _, kind, zone, owner, slot, index, card, eid, _, hidden, page, label, control,
     source, pc, need, count, *opening) = row
    if page:
        return dict(type="graveyard_page", next=page == 2)
    name = _card_names.get(source, "")
    option = {}
    if not kind:
        names = [_card_names[c] for j, c in enumerate(opening) if index & (1 << j)]
        text = "更换："+"、".join(names) if names else "保留全部"
        option.update(option_id=f"mulligan:{index}", label=text, target=None)
        prompt = "选择要重新抽取的起手牌"
    elif kind == 3:
        key, text = _symbols["options"][label-1]
        option.update(option_id=f"choose_one:{key}", label=text, target=None)
        prompt = f"{name} 选择 {need} 项"
    elif kind == 4:
        prompt = _symbols.get("confirmations", {}).get(str(pc), "是否发动？")
        option.update(option_id="optional:yes" if control == 1 else "optional:no",
                      label="发动" if control == 1 else "不发动", target=None)
    else:
        prompt = {5: f"为 {name} 从墓地选择目标", 6: f"为 {name} 选择融合材料"}.get(kind, f"为 {name} 选择目标")
        if control:
            option.update(option_id="fusion:confirm" if control == 1 else "fusion:cancel",
                          label="确认融合" if control == 1 else "取消融合", target=None)
        else:
            target = dict(zone=_zone_names[zone], owner="self" if owner == me else "opponent")
            option["target"] = target
            if zone == 3:
                option.update(option_id=f"leader:{owner}", label="己方主战者" if owner == me else "对方主战者")
            else:
                target["slot"] = slot
                if hidden:
                    prompt = ""
                else:
                    target["card"] = card
                    tag = "hand" if zone == 2 else "entity"
                    option.update(option_id=f"{tag}:{eid}", label=_card_names[card])
    return dict(type="choose", choice_kind=_kind_names[kind], prompt=prompt, option_index=index,
                option=option, option_count=count)


def _describe_illegal(game: Game, action: int) -> dict:
    """Fallback matching Rust search/live/describe.rs for illegal or out-of-range actions."""
    me = game.decision_player
    v = game._view(4, 1792, me)
    phase = v[3]
    if phase in (0, 2):
        if action == 61:
            return dict(type="graveyard_page", next=False)
        if action == 62:
            return dict(type="graveyard_page", next=True)
        # During a pending choice/mulligan, Rust maps 63..79 to graveyard_page*16+(action-63)
        # and every other action to action.wrapping_sub(45) (u64).
        if 63 <= action < 79:
            oi = action - 63
            if oi < 16:
                raw = np.empty(22, np.uint64)
                if LIB.swb_describe(game._state_ptr, 1, 45 + oi, raw.__array_interface__["data"][0], 22) == 1:
                    if not _TRAP_CODE():
                        return _describe_choice(raw.tolist())
        else:
            oi = (action - 45) & 0xFFFFFFFFFFFFFFFF
        if phase == 0:
            legal_cnt = sum(1 for a in game.legal_actions() if 45 <= a < 61)
            return dict(type="choose", choice_kind="generic", prompt="选择要重新抽取的起手牌",
                        option_index=oi, option=None, option_count=legal_cnt)
        # Pending choice (phase == 2): read choice metadata from first legal option if available.
        kind_name = _kind_names[0]
        prompt = ""
        count = int(v[67])
        for legal_act in game.legal_actions():
            if legal_act in (61, 62):
                continue
            raw = np.empty(22, np.uint64)
            if LIB.swb_describe(game._state_ptr, 1, legal_act, raw.__array_interface__["data"][0], 22) == 1:
                if not _TRAP_CODE():
                    info = _describe_choice(raw.tolist())
                    kind_name = info["choice_kind"]
                    prompt = info["prompt"]
                    count = info["option_count"]
                    if not prompt:
                        src = _read_card(v, 68)
                        src_name = src["name"] if src is not None else ""
                        if kind_name == "graveyard":
                            prompt = f"为 {src_name} 从墓地选择目标"
                        elif kind_name == "fusion":
                            prompt = f"为 {src_name} 选择融合材料"
                        elif kind_name in ("board", "hand"):
                            prompt = f"为 {src_name} 选择目标"
                    break
        return dict(type="choose", choice_kind=kind_name, prompt=prompt,
                    option_index=oi, option=None, option_count=count)

    # Main phase or terminated: mirror Rust match on action index.
    if action == 0:
        return dict(type="end_turn")
    if action == 111:
        return dict(type="use_extra_pp")
    if 1 <= action < 10:
        hi = action - 1
        c = _read_card(v, 92 + 10 * hi)
        return dict(type="play", hand_slot=hi, card=None if c is None else c["card_id"], mode="normal")
    if 10 <= action < 40:
        ai, ts = divmod(action - 10, 6)
        ac = _read_card(v, 272 + 16 * ai)
        if ts == 0:
            target = dict(zone="leader", owner="opponent")
        else:
            tc = _read_card(v, 272 + 16 * (5 + ts - 1))
            target = dict(zone="board", owner="opponent", slot=ts - 1,
                          card=None if tc is None else tc["card_id"])
        return dict(type="attack", attacker_slot=ai, attacker=None if ac is None else ac["card_id"], target=target)
    if 40 <= action < 45:
        bi = action - 40
        c = _read_card(v, 272 + 16 * bi)
        kind = "activate" if (c is not None and v[272 + 16 * bi + 14] in (2, 3, 5)) else "evolve"
        return dict(type=kind, board_slot=bi, card=None if c is None else c["card_id"])
    if 106 <= action < 111:
        bi = action - 106
        c = _read_card(v, 272 + 16 * bi)
        return dict(type="super_evolve", board_slot=bi, card=None if c is None else c["card_id"])
    if 79 <= action < 106:
        hi, k = divmod(action - 79, 3)
        c = _read_card(v, 92 + 10 * hi)
        return dict(type="play_special", hand_slot=hi, card=None if c is None else c["card_id"], special_index=k)
    return dict(type="unknown", action=action)


def describe_action(game, action):
    """Describe one command (legal or illegal) using only the decision player's view."""
    act = _as_int(action)
    if act < 0 or act >= (1 << 64):
        raise OverflowError("can't convert int to unsigned")
    if act < 112:
        raw = np.empty(22, np.uint64)
        st = LIB.swb_describe(game._state_ptr, 1, act, raw.__array_interface__["data"][0], 22)
        if _TRAP_CODE():
            raise RuntimeError(_TRAP_MSG())
        if st == 1:
            row = raw.tolist()
            slot, index, card, target_id = row[5:9]
            if row[1]:
                result = _describe_choice(row)
            elif act == 0:
                result = dict(type="end_turn")
            elif act == 111:
                result = dict(type="use_extra_pp")
            elif act < 10:
                result = dict(type="play", hand_slot=slot, card=card, mode="normal")
            elif act < 40:
                target = (dict(zone="board", owner="opponent", slot=index-1, card=target_id)
                          if index else dict(zone="leader", owner="opponent"))
                result = dict(type="attack", attacker_slot=slot, attacker=card, target=target)
            elif 79 <= act < 106:
                if row[12] == 255:
                    result = dict(type="begin_fusion", hand_slot=slot, card=card, special_index=index,
                                  mode="fusion", mode_type="fusion")
                else:
                    mode, typ, cost = _symbols["play_forms"][row[12]]
                    result = dict(type="play_special", hand_slot=slot, card=card, special_index=index,
                                  mode=mode, mode_type=typ, mode_cost=cost)
            else:
                kind = "activate" if row[10] else "super_evolve" if act >= 106 else "evolve"
                result = dict(type=kind, board_slot=slot, card=card)
            return json.dumps(result, ensure_ascii=False, separators=(",",":"), sort_keys=True)
    return json.dumps(_describe_illegal(game, act), ensure_ascii=False, separators=(",",":"), sort_keys=True)


from swb_search import (  # noqa: E402
    NetServer,
    Teacher,
    generate,
    m1_search_batch,
    m1_search_game,
    play_match,
)
