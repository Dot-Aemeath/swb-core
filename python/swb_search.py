"""NetServer, Teacher, and M1/Match/Datagen drivers for swb_native.

Implements exact swb_core.NetServer semantics (writable/contiguous/disjoint
buffer validation, NaN poisoning, non-finite detection, re-entrancy guard,
deadlock-free error propagation, multi-thread cross-game batching, and clean
recovery) and Wave-3 split state-machine scaffolding for search-worlds C ABI.
"""
from __future__ import annotations

from collections import deque
from concurrent.futures import ThreadPoolExecutor
import ctypes as ct
import math
from operator import index as _as_int
import threading
import time
from typing import Any

import numpy as np

OBS_SIZE = 896
OBS_V3_SIZE = 1024
OBS_V4_SIZE = 1792
ACTION_SIZE = 112

_DTYPE_U8 = np.dtype(np.uint8)
_DTYPE_F32 = np.dtype(np.float32)

# Packed belief tags matching search-worlds C ABI (#17 §4).
BELIEF_DEFAULT = 0
BELIEF_POOL = 1
BELIEF_ARCH = 2
BELIEF_ORACLE = 3
BELIEF_CHEAT = 4


def _check_rw_buffer(name: str, buf: Any, dtype: np.dtype) -> tuple[np.ndarray, int, int]:
    """Validate a 1D contiguous, aligned, writable NumPy buffer and return (arr, ptr, nbytes)."""
    if not isinstance(buf, np.ndarray):
        raise ValueError(f"{name} must be writable: expected 1D {dtype} ndarray")
    if buf.ndim != 1 or buf.dtype != dtype:
        raise ValueError(f"{name} must be 1D {dtype}, got ndim={buf.ndim}, dtype={buf.dtype}")
    if not buf.flags.writeable:
        raise ValueError(f"{name} must be writable")
    if not buf.flags.c_contiguous or not buf.flags.aligned:
        raise ValueError(f"{name} must be contiguous")
    ptr = buf.__array_interface__["data"][0]
    return buf, ptr, buf.nbytes


def _check_finite_params(params: list[tuple[str, float]]) -> None:
    for name, val in params:
        if not math.isfinite(float(val)):
            raise ValueError(f"{name} must be finite")


class _Request:
    __slots__ = ("obs", "masks", "n", "cond", "done", "result")

    def __init__(self, obs: np.ndarray, masks: np.ndarray | None, n: int):
        self.obs = obs
        self.masks = masks
        self.n = n
        self.cond = threading.Condition()
        self.done = False
        self.result: tuple[np.ndarray, np.ndarray] | None = None


class _Session:
    """RAII reservation for one active NetServer Python call (mirrors server.rs::Session)."""

    __slots__ = ("_server", "_closed")

    def __init__(self, server: NetServer):
        self._server = server
        self._closed = False

    def __enter__(self) -> _Session:
        return self

    def __exit__(self, exc_type, exc_val, exc_tb) -> None:
        self.release()

    def finish(self) -> None:
        err = None
        srv = self._server
        with srv._state_lock:
            err = srv._error
            srv._error = None
        self.release()
        if err is not None:
            raise err

    def release(self) -> None:
        if self._closed:
            return
        self._closed = True
        srv = self._server
        with srv._state_lock:
            srv._serving = False
            srv._error = None
            srv._failed = False
            srv._busy = False


class NetServer:
    """Shared batching server for value and policy evaluation (parity with swb_core.NetServer).

    The callback ``func(n)`` reads ``obs_buf[:n*obs_size]`` (uint8) and optional
    ``mask_buf[:n*112]`` (uint8), and must overwrite ``val_buf[:n]`` (float32)
    and ``logits_buf[:n*112]`` (float32) with finite values on every call.
    """

    def __init__(
        self,
        func,
        obs_buf: np.ndarray,
        val_buf: np.ndarray,
        logits_buf: np.ndarray | None,
        min_rows: int = 256,
        max_wait_us: int = 3000,
        obs_size: int = OBS_SIZE,
        *,
        mask_buf: np.ndarray | None = None,
    ):
        if not callable(func):
            raise ValueError("evaluation callback must be callable")
        obs_w = _as_int(obs_size)
        if obs_w not in (OBS_SIZE, OBS_V3_SIZE, OBS_V4_SIZE):
            raise ValueError(
                f"NetServer obs_size must be {OBS_SIZE}, {OBS_V3_SIZE} or {OBS_V4_SIZE}, got {obs_w}"
            )
        min_r = _as_int(min_rows)
        wait_us = _as_int(max_wait_us)
        if min_r < 0 or wait_us < 0:
            raise OverflowError("min_rows and max_wait_us must be non-negative")

        obs_arr, obs_ptr, obs_bytes = _check_rw_buffer("obs_buf", obs_buf, _DTYPE_U8)
        val_arr, val_ptr, val_bytes = _check_rw_buffer("val_buf", val_buf, _DTYPE_F32)
        spans: list[tuple[str, int, int]] = [
            ("obs_buf", obs_ptr, obs_ptr + obs_bytes),
            ("val_buf", val_ptr, val_ptr + val_bytes),
        ]
        cap = min(obs_arr.shape[0] // obs_w, val_arr.shape[0])

        logits_arr = None
        if logits_buf is not None:
            logits_arr, lg_ptr, lg_bytes = _check_rw_buffer("logits_buf", logits_buf, _DTYPE_F32)
            spans.append(("logits_buf", lg_ptr, lg_ptr + lg_bytes))
            cap = min(cap, logits_arr.shape[0] // ACTION_SIZE)

        mask_arr = None
        if mask_buf is not None:
            mask_arr, mk_ptr, mk_bytes = _check_rw_buffer("mask_buf", mask_buf, _DTYPE_U8)
            spans.append(("mask_buf", mk_ptr, mk_ptr + mk_bytes))
            cap = min(cap, mask_arr.shape[0] // ACTION_SIZE)

        # Pairwise aliasing check in declaration order so the offending later
        # buffer name appears in the error message (matching server.rs borrows).
        for j in range(1, len(spans)):
            name_j, lo_j, hi_j = spans[j]
            for i in range(j):
                name_i, lo_i, hi_i = spans[i]
                if lo_i < hi_j and lo_j < hi_i:
                    raise ValueError(f"{name_j} must not alias {name_i}")

        if cap == 0:
            raise ValueError("buffers too small")

        self._func = func
        self._obs = obs_arr
        self._val = val_arr
        self._logits = logits_arr
        self._masks = mask_arr
        self._obs_size = obs_w
        self._cap = cap
        self._min_rows = max(1, min(min_r, cap))
        self._max_wait = wait_us * 1e-6

        self._q_lock = threading.Lock()
        self._q_cond = threading.Condition(self._q_lock)
        self._reqs: list[_Request] = []
        self._q_rows = 0
        self._first_at: float | None = None
        self._q_done = False

        self._state_lock = threading.Lock()
        self._serving = False
        self._busy = False
        self._failed = False
        self._error: BaseException | None = None
        self._direct_lock = threading.Lock()

        self._stats_lock = threading.Lock()
        self._calls = 0
        self._rows = 0
        self._requests = 0
        self._max_rows = 0

    @classmethod
    def _value_only(
        cls,
        func,
        obs_buf: np.ndarray,
        val_buf: np.ndarray,
        obs_size: int = OBS_SIZE,
    ) -> NetServer:
        return cls(func, obs_buf, val_buf, None, 1, 0, obs_size, mask_buf=None)

    @property
    def _has_policy(self) -> bool:
        return self._logits is not None

    @property
    def _needs_masks(self) -> bool:
        return self._masks is not None

    @property
    def _capacity(self) -> int:
        return self._cap

    def stats(self) -> dict[str, int]:
        with self._stats_lock:
            return {
                "calls": self._calls,
                "rows": self._rows,
                "requests": self._requests,
                "max_rows": self._max_rows,
            }

    def _begin(self) -> _Session:
        with self._state_lock:
            if self._busy:
                raise RuntimeError("evaluation server already in use")
            self._busy = True
            self._failed = False
            self._error = None
        return _Session(self)

    def _fail(self, err: BaseException) -> None:
        with self._state_lock:
            if self._error is None:
                self._error = err
            self._failed = True

    def _evaluate_chunk_inplace(self, n: int) -> None:
        """Poison outputs with NaN, call func(n), and verify finite outputs."""
        if self._obs.shape[0] < n * self._obs_size:
            raise ValueError("obs_buf shrank during evaluation")
        if self._masks is not None and self._masks.shape[0] < n * ACTION_SIZE:
            raise ValueError("mask_buf shrank during evaluation")
        if self._val.shape[0] < n:
            raise ValueError("val_buf shrank during evaluation")
        self._val[:n].fill(np.nan)
        if self._logits is not None:
            if self._logits.shape[0] < n * ACTION_SIZE:
                raise ValueError("logits_buf shrank during evaluation")
            self._logits[:n * ACTION_SIZE].fill(np.nan)

        self._func(n)

        if self._val.shape[0] < n:
            raise ValueError("val_buf shrank during evaluation")
        vals = self._val[:n]
        if not np.isfinite(vals).all():
            raise FloatingPointError("non-finite value in val_buf")
        if self._logits is not None:
            if self._logits.shape[0] < n * ACTION_SIZE:
                raise ValueError("logits_buf shrank during evaluation")
            lg = self._logits[:n * ACTION_SIZE]
            if not np.isfinite(lg).all():
                raise FloatingPointError("non-finite value in logits_buf")

    def _evaluate_requests(self, reqs: list[_Request]) -> list[tuple[np.ndarray, np.ndarray]]:
        actions = ACTION_SIZE if self._logits is not None else 0
        width = self._obs_size
        res = [(np.empty(r.n, _DTYPE_F32), np.empty(r.n * actions, _DTYPE_F32)) for r in reqs]
        rows = [(i, j) for i, r in enumerate(reqs) for j in range(r.n)]
        calls = 0
        max_rows = 0

        for base in range(0, len(rows), self._cap):
            chunk = rows[base:base + self._cap]
            n = len(chunk)
            if self._obs.shape[0] < n * width:
                raise ValueError("obs_buf shrank during evaluation")
            if self._masks is not None and self._masks.shape[0] < n * ACTION_SIZE:
                raise ValueError("mask_buf shrank during evaluation")

            # Fast path: single contiguous request filling the entire chunk.
            if len(reqs) == 1 and base == 0 and n == reqs[0].n:
                r0 = reqs[0]
                self._obs[:n * width] = r0.obs[:n * width]
                if self._masks is not None:
                    if r0.masks is None or r0.masks.shape[0] < n * ACTION_SIZE:
                        raise ValueError("network request missing legal mask")
                    self._masks[:n * ACTION_SIZE] = r0.masks[:n * ACTION_SIZE]
            else:
                for k, (i, j) in enumerate(chunk):
                    r = reqs[i]
                    self._obs[k * width:(k + 1) * width] = r.obs[j * width:(j + 1) * width]
                    if self._masks is not None:
                        if r.masks is None or r.masks.shape[0] < (j + 1) * ACTION_SIZE:
                            raise ValueError("network request missing legal mask")
                        self._masks[k * ACTION_SIZE:(k + 1) * ACTION_SIZE] = (
                            r.masks[j * ACTION_SIZE:(j + 1) * ACTION_SIZE]
                        )

            calls += 1
            if n > max_rows:
                max_rows = n
            self._evaluate_chunk_inplace(n)

            if len(reqs) == 1 and base == 0 and n == reqs[0].n:
                res[0][0][:] = self._val[:n]
                if self._logits is not None:
                    res[0][1][:] = self._logits[:n * actions]
            else:
                vals = self._val
                lg = self._logits
                for k, (i, j) in enumerate(chunk):
                    res[i][0][j] = vals[k]
                    if lg is not None:
                        res[i][1][j * actions:(j + 1) * actions] = lg[k * actions:(k + 1) * actions]

        with self._stats_lock:
            self._calls += calls
            self._rows += len(rows)
            self._requests += len(reqs)
            if max_rows > self._max_rows:
                self._max_rows = max_rows
        return res

    def _run_batch(self, reqs: list[_Request]) -> None:
        outputs: list[tuple[np.ndarray, np.ndarray]] | None = None
        if not self._failed:
            try:
                outputs = self._evaluate_requests(reqs)
            except BaseException as exc:
                self._fail(exc)
                outputs = None
        for idx, r in enumerate(reqs):
            with r.cond:
                r.result = None if outputs is None else outputs[idx]
                r.done = True
                r.cond.notify_all()

    def _next_batch(self) -> list[_Request] | None:
        with self._q_cond:
            while True:
                if self._reqs:
                    now = time.monotonic()
                    waited = self._max_wait if self._first_at is None else (now - self._first_at)
                    if self._q_rows >= self._min_rows or waited >= self._max_wait or self._q_done:
                        batch = self._reqs
                        self._reqs = []
                        self._q_rows = 0
                        self._first_at = None
                        return batch
                    self._q_cond.wait(timeout=max(0.0, self._max_wait - waited))
                    continue
                if self._q_done:
                    return None
                self._q_cond.wait()

    def _submit(
        self,
        obs: np.ndarray,
        masks: np.ndarray | None,
        n: int,
    ) -> tuple[np.ndarray, np.ndarray] | None:
        """Submit n encoded observations and wait for (values, logits), or None on failure."""
        if self._failed:
            return None
        if n == 0:
            actions = ACTION_SIZE if self._logits is not None else 0
            return np.empty(0, _DTYPE_F32), np.empty(0, _DTYPE_F32) if actions else np.empty(0, _DTYPE_F32)
        obs_1d = np.ascontiguousarray(obs, dtype=_DTYPE_U8).ravel()
        if obs_1d.shape[0] != n * self._obs_size:
            self._fail(ValueError(f"expected {n * self._obs_size} obs bytes, got {obs_1d.shape[0]}"))
            return None
        mask_1d = None
        if masks is not None:
            mask_1d = np.ascontiguousarray(masks, dtype=_DTYPE_U8).ravel()
            if mask_1d.shape[0] != n * ACTION_SIZE:
                self._fail(ValueError(f"expected {n * ACTION_SIZE} mask bytes, got {mask_1d.shape[0]}"))
                return None

        req = _Request(obs_1d, mask_1d, n)
        if not self._serving:
            with self._direct_lock:
                self._run_batch([req])
        else:
            with self._q_cond:
                self._q_rows += n
                if self._first_at is None:
                    self._first_at = time.monotonic()
                self._reqs.append(req)
                self._q_cond.notify()

        with req.cond:
            while not req.done:
                req.cond.wait()
        return None if self._failed else req.result

    def _eval_direct_inplace(self, n: int) -> None:
        """Zero-copy single-batch evaluation when caller already populated obs_buf/mask_buf."""
        if n <= 0:
            return
        if n > self._cap:
            raise ValueError(f"inplace batch {n} exceeds NetServer capacity {self._cap}")
        self._evaluate_chunk_inplace(n)
        with self._stats_lock:
            self._calls += 1
            self._rows += n
            self._requests += 1
            if n > self._max_rows:
                self._max_rows = n

    def _serve(self, work):
        """Run ``work()`` on a worker thread while this thread serves batched callbacks."""
        session = self._begin()
        with self._q_cond:
            self._q_done = False
            self._reqs.clear()
            self._q_rows = 0
            self._first_at = None
        with self._state_lock:
            self._serving = True

        worker_result: list[Any] = [None]
        worker_exc: list[BaseException | None] = [None]

        def runner():
            try:
                worker_result[0] = work()
            except BaseException as exc:
                worker_exc[0] = exc
            finally:
                with self._q_cond:
                    self._q_done = True
                    self._q_cond.notify_all()

        t = threading.Thread(target=runner, name="swb-net-worker", daemon=True)
        t.start()
        try:
            while True:
                batch = self._next_batch()
                if batch is None:
                    break
                self._run_batch(batch)
        finally:
            t.join()
        # Session.finish() raises callback/NaN errors first, matching server.rs.
        session.finish()
        if worker_exc[0] is not None:
            raise worker_exc[0]
        return worker_result[0]


def _with_servers(servers: list[NetServer | None], work):
    """Reserve servers for play_match / generate (mirrors py/teacher.rs::with_servers)."""
    shared: NetServer | None = None
    direct_servers: list[NetServer] = []
    seen_ids: set[int] = set()
    for srv in servers:
        if srv is None or id(srv) in seen_ids:
            continue
        seen_ids.add(id(srv))
        if not srv._has_policy:
            direct_servers.append(srv)
        elif shared is not None:
            raise ValueError("network teachers must share one NetServer")
        else:
            shared = srv

    sessions: list[_Session] = []
    try:
        for ds in direct_servers:
            sessions.append(ds._begin())
        if shared is not None:
            result = shared._serve(work)
        else:
            result = work()
    except BaseException:
        for s in sessions:
            s.release()
        raise
    for s in sessions:
        s.finish()
    return result


# ---------------------------------------------------------------------------
# Wave 3 Scaffolding: Belief validation/packing, Teacher, M1, play_match, generate
# Ready to snap directly onto search-worlds' split state-machine C ABI (#17 §4).
# ---------------------------------------------------------------------------


def _pack_belief(
    kind: str,
    data: dict | None,
    card_index: dict[int, dict],
) -> tuple[int, np.ndarray, np.ndarray]:
    """Validate and pack belief into (tag, belief_u64, belief_f64) matching #17 §4."""
    if kind == "cheat":
        return BELIEF_CHEAT, np.array([BELIEF_CHEAT], np.uint64), np.empty(0, np.float64)
    if kind == "oracle":
        return BELIEF_ORACLE, np.array([BELIEF_ORACLE], np.uint64), np.empty(0, np.float64)
    if kind == "pool":
        if not isinstance(data, dict):
            raise ValueError("pool needs {class_id: [card ids]}")
        u64_out = [BELIEF_POOL, len(data)]
        for cls_k, ids in data.items():
            cls = _as_int(cls_k)
            if not 0 <= cls <= 7:
                raise ValueError(f"invalid class id {cls}")
            id_list = [_as_int(cid) for cid in ids]
            for cid in id_list:
                if cid not in card_index:
                    raise ValueError(f"unknown card id {cid}")
            u64_out.append(cls)
            u64_out.append(len(id_list))
            u64_out.extend(id_list)
        return BELIEF_POOL, np.asarray(u64_out, np.uint64), np.empty(0, np.float64)
    if kind == "arch":
        if not isinstance(data, dict):
            raise ValueError("arch needs per-class entries")
        u64_out = [BELIEF_ARCH, len(data)]
        f64_out: list[float] = []
        for cls_k, spec in data.items():
            cls = _as_int(cls_k)
            if not 0 <= cls <= 7:
                raise ValueError(f"invalid class id {cls}")
            if not isinstance(spec, dict):
                raise ValueError("arch class spec must be a dict")
            alpha = float(spec.get("alpha", 0.05))
            if not math.isfinite(alpha) or alpha < 0.0:
                raise ValueError("arch alpha must be finite and non-negative")
            if "entries" not in spec:
                raise ValueError("missing entries")
            raw_entries = list(spec["entries"])
            allowed_raw = spec.get("allowed_ids")
            allowed_set: set[int] | None = None
            allowed_list: list[int] = []
            if allowed_raw is not None:
                allowed_list = [_as_int(cid) for cid in allowed_raw]
                if not allowed_list:
                    raise ValueError("allowed_ids must not be empty")
                allowed_set = set()
                for cid in allowed_list:
                    card = card_index.get(cid)
                    if card is None:
                        raise ValueError(f"unknown card id {cid}")
                    if not card.get("is_collectible", False):
                        raise ValueError(f"allowed_ids contains non-collectible card {cid}")
                    if card["class_id"] not in (0, cls):
                        raise ValueError(f"allowed_ids contains off-class card {cid}")
                    allowed_set.add(cid)

            f64_out.append(alpha)
            u64_out.extend((cls, len(raw_entries), len(allowed_list)))
            u64_out.extend(allowed_list)

            for ids, lp, fids, fw in raw_entries:
                lp_f = float(lp)
                if not math.isfinite(lp_f):
                    raise ValueError("arch log_prior must be finite")
                id_list = [_as_int(cid) for cid in ids]
                fid_list = [_as_int(cid) for cid in fids]
                fw_list = [float(w) for w in fw]
                if len(fid_list) != len(fw_list) or any(not math.isfinite(w) or w < 0.0 for w in fw_list):
                    raise ValueError("arch needs a finite non-negative weight per filler card")
                for cid in id_list:
                    if cid not in card_index:
                        raise ValueError(f"unknown card id {cid}")
                    if allowed_set is not None and cid not in allowed_set:
                        raise ValueError(f"entry card {cid} not in allowed_ids")
                for cid in fid_list:
                    if cid not in card_index:
                        raise ValueError(f"unknown card id {cid}")
                    if allowed_set is not None and cid not in allowed_set:
                        raise ValueError(f"filler card {cid} not in allowed_ids")
                u64_out.extend((len(id_list), len(fid_list)))
                u64_out.extend(id_list)
                u64_out.extend(fid_list)
                f64_out.append(lp_f)
                f64_out.extend(fw_list)
        return BELIEF_ARCH, np.asarray(u64_out, np.uint64), np.asarray(f64_out, np.float64)
    raise ValueError(f"unknown belief {kind}")


def _validate_m1_cfg(
    *,
    worlds: int,
    top_k: int,
    horizon: int,
    prior_coef: float,
    skip_prob: float,
    rollout_temp: float,
    lethal_budget: int,
    blend_prev: float,
    min_cand_prob: float,
    stage1_worlds: int,
    stage2_keep: int,
    close_margin: float,
    early_margin: float,
    evo_val: float,
    sevo_val: float,
) -> None:
    """Match Rust source/swb-core/src/search/rollout.rs::M1Cfg::validate exactly."""
    if _as_int(top_k) == 0:
        raise ValueError("top_k must be positive")
    _check_finite_params([
        ("prior_coef", prior_coef),
        ("skip_prob", skip_prob),
        ("rollout_temp", rollout_temp),
        ("blend_prev", blend_prev),
        ("min_cand_prob", min_cand_prob),
        ("close_margin", close_margin),
        ("early_margin", early_margin),
        ("evo_val", evo_val),
        ("sevo_val", sevo_val),
    ])
    if not 0.0 <= float(blend_prev) <= 1.0:
        raise ValueError("blend_prev must be in [0, 1]")


class Teacher:
    """Search teacher with public/oracle belief, heuristic/NetServer eval, and line cache.

    Wave 1.5 provides complete parameter/belief/evaluator validation and packing;
    Wave 3 connects `act`, `analyze`, `lethal_check`, and `m1_search_*` to the
    native `search-worlds` C ABI exports (`swb_lethal_lane`, `swb_m1_*`, `swb_teacher_*`).
    """

    def __init__(
        self,
        worlds: int = 6,
        beam: int = 24,
        per_root: int = 2,
        max_depth: int = 40,
        node_cap: int = 20000,
        reply: bool = True,
        reply_beam: int = 6,
        reply_depth: int = 30,
        reply_node_cap: int = 4000,
        reply_firsts: int = 6,
        reply_per_first: int = 3,
        reply_cap: int = 14,
        lethal_budget: int = 3000,
        threads: int = 1,
        seed: int = 0,
    ):
        import swb_native as _sn
        if _sn._table is None:
            raise RuntimeError("call swb_core.load_bundle(path) first")
        self._cfg = {
            "worlds": _as_int(worlds),
            "beam": _as_int(beam),
            "per_root": _as_int(per_root),
            "max_depth": _as_int(max_depth),
            "node_cap": _as_int(node_cap),
            "reply": bool(reply),
            "reply_beam": _as_int(reply_beam),
            "reply_depth": _as_int(reply_depth),
            "reply_node_cap": _as_int(reply_node_cap),
            "reply_firsts": _as_int(reply_firsts),
            "reply_per_first": _as_int(reply_per_first),
            "reply_cap": _as_int(reply_cap),
            "lethal_budget": _as_int(lethal_budget),
            "threads": _as_int(threads),
            "prior_k": 0,
            "leaf_top": 0,
            "reply_leaf_top": 0,
            "step_prior_k": 0,
            "reply_prior_k": 0,
            "neural_beam": False,
            "reply_weight": 1.0,
            "reuse_lines": True,
        }
        self._seed = _as_int(seed)
        self._calls = 0
        self._memory = _TurnMemory()
        self._lines = _LineCache()
        self._belief_kind = "pool"
        self._belief_tag = BELIEF_DEFAULT
        self._belief_u64 = np.array([BELIEF_DEFAULT], np.uint64)
        self._belief_f64 = np.empty(0, np.float64)
        self._burst_ids: set[int] | None = None
        # Damage cards, then cards that restore PP or reduce costs.
        self._burst_bits = np.zeros(128, np.uint64)
        self._server: NetServer | None = None
        self._alpha = 1.0
        self._win_value = 1.0
        self._weights = {
            "ephemeral": 1.0,
            "hand_card": 0.9,
            "hand_power": 0.0,
            "hand_power_cap": 10.0,
            "evo_point": 0.8,
            "super_evo_point": 1.4,
        }

    @property
    def _is_public_belief(self) -> bool:
        return self._belief_tag in (BELIEF_DEFAULT, BELIEF_POOL, BELIEF_ARCH)

    def _clear_net_pruning(self) -> None:
        self._cfg["prior_k"] = 0
        self._cfg["leaf_top"] = 0
        self._cfg["reply_leaf_top"] = 0
        self._cfg["step_prior_k"] = 0
        self._cfg["reply_prior_k"] = 0

    def set_belief(self, kind: str, data: dict | None = None) -> None:
        import swb_native as _sn
        if _sn._table is None:
            raise RuntimeError("call swb_core.load_bundle(path) first")
        card_map = {c["card_id"]: c for c in _sn._table.cards}
        tag, u64_buf, f64_buf = _pack_belief(kind, data, card_map)
        self._belief_kind = kind
        self._belief_tag = tag
        self._belief_u64 = u64_buf
        self._belief_f64 = f64_buf
        self._lines.invalidate()

    def set_evaluator(
        self,
        func,
        obs_buf: np.ndarray,
        val_buf: np.ndarray,
        win_value: float = 1.0,
        alpha: float = 1.0,
        *,
        obs_size: int = OBS_SIZE,
    ) -> None:
        _check_finite_params([("alpha", alpha), ("win_value", win_value)])
        if float(win_value) <= 0.0:
            raise ValueError("win_value must be positive")
        srv = NetServer._value_only(func, obs_buf, val_buf, obs_size)
        self._clear_net_pruning()
        self._server = srv
        self._alpha = float(alpha)
        self._win_value = float(win_value)

    def set_net(
        self,
        server: NetServer,
        alpha: float = 1.0,
        prior_k: int = 0,
        leaf_top: int = 0,
        reply_leaf_top: int = 0,
        win_value: float = 1.0,
        step_prior_k: int = 0,
        reply_prior_k: int = 0,
        neural_beam: bool = False,
    ) -> None:
        if not isinstance(server, NetServer):
            raise TypeError("expected NetServer")
        _check_finite_params([("alpha", alpha), ("win_value", win_value)])
        if float(win_value) <= 0.0:
            raise ValueError("win_value must be positive")
        self._server = server
        self._alpha = float(alpha)
        self._win_value = float(win_value)
        self._cfg["prior_k"] = _as_int(prior_k)
        self._cfg["leaf_top"] = _as_int(leaf_top)
        self._cfg["reply_leaf_top"] = _as_int(reply_leaf_top)
        self._cfg["step_prior_k"] = _as_int(step_prior_k)
        self._cfg["reply_prior_k"] = _as_int(reply_prior_k)
        self._cfg["neural_beam"] = bool(neural_beam)

    def use_heuristic(self) -> None:
        self._server = None
        self._clear_net_pruning()

    def set_heuristic(
        self,
        ephemeral: float | None = None,
        hand_card: float | None = None,
        hand_power: float | None = None,
        hand_power_cap: float | None = None,
        evo_point: float | None = None,
        super_evo_point: float | None = None,
    ) -> None:
        params = [
            ("ephemeral", 0.0 if ephemeral is None else ephemeral),
            ("hand_card", 0.0 if hand_card is None else hand_card),
            ("hand_power", 0.0 if hand_power is None else hand_power),
            ("hand_power_cap", 0.0 if hand_power_cap is None else hand_power_cap),
            ("evo_point", 0.0 if evo_point is None else evo_point),
            ("super_evo_point", 0.0 if super_evo_point is None else super_evo_point),
        ]
        _check_finite_params(params)
        for k, v in (
            ("ephemeral", ephemeral),
            ("hand_card", hand_card),
            ("hand_power", hand_power),
            ("hand_power_cap", hand_power_cap),
            ("evo_point", evo_point),
            ("super_evo_point", super_evo_point),
        ):
            if v is not None:
                self._weights[k] = float(v)
        self.use_heuristic()

    def set_burst_cards(self, ids) -> None:
        import swb_native as _sn
        id_set = {_as_int(x) for x in ids}
        self._burst_ids = id_set
        bits = np.zeros(128, np.uint64)
        if _sn._table is not None:
            for idx, card in enumerate(_sn._table.cards, 1):
                word, bit = divmod(idx, 64)
                for base, cid in ((0, card["card_id"]), (64, -card["card_id"])):
                    if cid in id_set:
                        bits[base + word] |= np.uint64(1 << bit)
        self._burst_bits = bits

    @property
    def reply_weight(self) -> float:
        return self._cfg["reply_weight"]

    @reply_weight.setter
    def reply_weight(self, w: float) -> None:
        _check_finite_params([("reply_weight", w)])
        self._cfg["reply_weight"] = max(0.0, min(1.0, float(w)))

    @property
    def prior_k(self) -> int:
        return self._cfg["prior_k"]

    @prior_k.setter
    def prior_k(self, k: int) -> None:
        self._cfg["prior_k"] = _as_int(k)

    @property
    def threads(self) -> int:
        return self._cfg["threads"]

    @threads.setter
    def threads(self, n: int) -> None:
        self._cfg["threads"] = _as_int(n)

    @property
    def reuse_lines(self) -> bool:
        return self._cfg["reuse_lines"]

    @reuse_lines.setter
    def reuse_lines(self, on: bool) -> None:
        if not on:
            self._lines.invalidate()
        self._cfg["reuse_lines"] = bool(on)

    @property
    def reused(self) -> int:
        return self._lines.reused

    def lethal_check(self, game, budget: int = 20000) -> tuple[bool, int, int]:
        import swb_native as _sn
        if not hasattr(_sn.LIB, "swb_lethal_lane"):
            raise NotImplementedError("build lacks swb_lethal_lane (Wave 3 search-worlds ABI)")
        out = np.zeros(36, np.uint64)
        _sn._invoke(_sn.LIB.swb_lethal_lane, game._state, _as_int(budget), self._burst_bits, out)
        found = bool(out[0])
        bound = int(np.int64(out[34]))
        enemy_hp = int(out[35])
        return found, bound, enemy_hp

    def act(self, game) -> int:
        if self._cfg["reuse_lines"]:
            cached = self._lines.take(game)
            if cached is not None:
                self._memory.visit(game)
                return cached
        info = self.analyze(game)
        if self._cfg["reuse_lines"]:
            # Only a line proven lethal in every world is replayed.
            self._lines.store(game, info["line"] if info["all_lethal"] else (), info["action"])
        return info["action"]

    def analyze(self, game) -> dict[str, Any]:
        session = self._server._begin() if self._server is not None else None
        try:
            seed = _u64(_u64(self._seed) * _GOLDEN) ^ _u64(self._calls + 1)
            info, fault = self._search(game, seed, self._memory.visit(game), self._cfg["threads"])
            if session is not None:
                session.finish()
                session = None
        finally:
            if session is not None:
                session.release()
        if fault:
            raise RuntimeError(fault)
        self._calls += 1
        return info

    def _search(self, game, seed: int, visited, threads: int) -> tuple[dict[str, Any], str | None]:
        """Run one native search. The caller holds the evaluation server."""
        import swb_native as _sn
        c, w, srv = self._cfg, self._weights, self._server
        words = np.array([
            c["worlds"], c["beam"], c["per_root"], c["max_depth"], c["node_cap"], c["leaf_top"], c["step_prior_k"],
            c["reply"], c["reply_beam"], c["reply_depth"], c["reply_node_cap"], c["reply_leaf_top"], c["reply_prior_k"],
            c["reply_firsts"], c["reply_per_first"], c["reply_cap"], c["lethal_budget"], threads, c["prior_k"],
            srv is not None, srv is not None and srv._has_policy, srv is not None and srv._needs_masks,
            OBS_SIZE if srv is None else srv._obs_size, srv is not None and c["neural_beam"],
            not self._is_public_belief, self._burst_ids is not None,
        ], np.uint64)
        floats = np.array([
            c["reply_weight"], max(0.0, min(1.0, self._alpha)), 1.0 if srv is None else self._win_value,
            w["ephemeral"], w["hand_card"], w["hand_power"], w["hand_power_cap"], w["evo_point"], w["super_evo_point"],
        ], _DTYPE_F32)
        out = np.zeros(256, np.uint64)
        q = np.zeros(ACTION_SIZE, _DTYPE_F32)
        keys = np.fromiter(visited, np.uint64, len(visited))
        burst = self._burst_bits if self._burst_ids is not None else np.empty(0, np.uint64)
        callback = _EVAL_FN(0) if srv is None else _evaluator(srv, game._unknown)
        started = time.perf_counter_ns()
        _sn.LIB.swb_set_evaluator(ct.cast(callback, ct.c_void_p).value or 0)
        try:
            _sn._invoke(_sn.LIB.swb_teacher, game._state, self._belief_u64, self._belief_f64, burst, keys,
                        words, floats, _u64(seed), out, q)
        finally:
            _sn.LIB.swb_set_evaluator(0)
        n, m = int(out[13]), int(out[14])
        trivial = bool(out[4])
        info = {
            "action": int(out[0]),
            "q": list(zip(out[15:15 + n].tolist(), q[:n].tolist())),
            "lethal_worlds": int(out[2]),
            "worlds": int(out[3]),
            "micros": 0 if trivial else (time.perf_counter_ns() - started) // 1000,
            "trivial": trivial,
            "line": out[127:127 + m].tolist(),
            "all_lethal": bool(out[5]),
            "stats": dict(zip(_STATS, out[6:13].tolist())),
        }
        fault = int(out[1])
        return info, f"search failed on turn {game.turn} ({_FAULTS[fault]})" if fault else None


_U64_MASK = 0xFFFFFFFFFFFFFFFF
_GOLDEN = 0x9E3779B97F4A7C15
_STATS = ("expanded", "evaluated", "eval_calls", "leaves", "errors", "lethal_nodes", "lethal_skipped")
_FAULTS = (None, "InvalidWorld", "NoLegalAction", "MissingOrNonFiniteValue", "NonFiniteLogit", "NonFiniteScore",
           "Cancelled")
_EVAL_FN = ct.CFUNCTYPE(ct.c_int32, ct.c_void_p, ct.c_void_p, ct.c_uint64, ct.c_void_p, ct.c_void_p)


def _u64(x: int) -> int:
    return _as_int(x) & _U64_MASK


def _span(address: int, kind, n: int) -> np.ndarray:
    return np.ctypeslib.as_array((kind * n).from_address(address))


def _overlay_rows(unknown, data, rows):
    import swb_native as _sn
    for i in range(rows):
        _sn._invoke(_sn.LIB.swb_overlay, unknown._raw, data[i * OBS_V4_SIZE:(i + 1) * OBS_V4_SIZE])


def _evaluator(srv: NetServer, unknown):
    """Callback for one native search. It blocks until its batch is answered."""
    def evaluate(obs, masks, rows, values, logits):
        try:
            n = int(rows)
            data = _span(obs, ct.c_uint8, n * srv._obs_size)
            if unknown is not None and srv._obs_size == OBS_V4_SIZE:
                data = data.copy()
                _overlay_rows(unknown, data, n)
            mask = _span(masks, ct.c_uint8, n * ACTION_SIZE) if masks else None
            result = srv._submit(data, mask, n)
            if result is None:
                return 0
            _span(values, ct.c_float, n)[:] = result[0]
            if logits:
                _span(logits, ct.c_float, n * ACTION_SIZE)[:] = result[1]
            return 1
        except BaseException as exc:
            srv._fail(exc)
            return 0

    return _EVAL_FN(evaluate)


def _public_key(game) -> int:
    import swb_native as _sn
    out = np.empty(1, np.uint64)
    _sn._invoke(_sn.LIB.swb_public_key, game._state, game.decision_player, out)
    return int(out[0])


class _TurnMemory:
    """Public positions a player has passed through during the current turn."""

    def __init__(self):
        self._turn = None
        self._current = None
        self._keys: set[int] = set()

    def visit(self, game) -> frozenset[int]:
        turn, decision = game.turn, game._decision_id()
        if self._current is not None:
            prior, key = self._current
            if decision == prior and turn == self._turn:
                return frozenset(self._keys)
            if turn == self._turn and game._previous is not None and game._previous[0] == prior:
                self._keys.add(key)
            else:
                # Same turn number in a different game or search branch.
                self._keys.clear()
        self._turn = turn
        self._current = (decision, _public_key(game))
        return frozenset(self._keys)


class _LineCache:
    """Replay a proven line only while each move reaches its predicted public state."""

    def __init__(self):
        self.reused = 0
        self.invalidate()

    def invalidate(self) -> None:
        self._expected = None
        self._line: deque[tuple[int, int]] = deque()

    def take(self, game) -> int | None:
        if not self._line:
            return None
        key, action = self._line.popleft()
        if self._expected != game._previous or _public_key(game) != key or not game.mask()[action]:
            self.invalidate()
            return None
        self._expected = (game._decision_id(), action)
        self.reused += 1
        return action

    def store(self, game, line, action: int) -> None:
        import swb_native as _sn
        self.invalidate()
        if len(line) < 2 or line[0] != action:
            return
        moves = np.array(line, np.uint64)
        out = np.empty(len(line) + 1, np.uint64)
        _sn._invoke(_sn.LIB.swb_line_keys, game._state, moves, out)
        n = int(out[0])
        self._line.extend(zip(out[1:n + 1].tolist(), line[1:n + 1]))
        if self._line:
            self._expected = (game._decision_id(), action)


class _SplitMix:
    """Search RNG shared with the reference engine."""

    def __init__(self, seed: int):
        self._state = _u64(seed) ^ _GOLDEN

    def next(self) -> int:
        self._state = z = (self._state + _GOLDEN) & _U64_MASK
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & _U64_MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & _U64_MASK
        return z ^ (z >> 31)

    def below(self, n: int) -> int:
        return 0 if n <= 1 else ((self.next() >> 11) * n) >> 53


def _require_m1_net(teacher: Teacher) -> NetServer:
    if not isinstance(teacher, Teacher):
        raise TypeError("expected Teacher")
    srv = teacher._server
    if srv is None or not srv._has_policy:
        raise ValueError("value server required (call set_net first)")
    return srv


def _run_m1(
    teacher: Teacher,
    lanes: np.ndarray,
    seeds: np.ndarray,
    *,
    allow_privileged: bool,
    worlds: int,
    top_k: int,
    horizon: int,
    prior_coef: float,
    skip_prob: float,
    rollout_temp: float,
    lethal_budget: int,
    blend_prev: float,
    min_cand_prob: float,
    stage1_worlds: int,
    stage2_keep: int,
    close_margin: float,
    early_margin: float,
    evo_val: float,
    sevo_val: float,
    finalists_only: bool,
    combo_prefixes: bool,
    unknown=None,
):
    import swb_native as _sn
    srv = _require_m1_net(teacher)
    n_pos = len(lanes)
    if n_pos == 0:
        return []
    n_worlds = 1 if teacher._belief_tag == BELIEF_CHEAT else max(1, _as_int(worlds))
    sizes = np.zeros(5, np.uint64)
    _sn._invoke(_sn.LIB.swb_m1_sizes, n_pos, n_worlds, 32, sizes)
    n_worlds_buf, max_slots, u64_len, f32_len, max_rows = (int(x) for x in sizes)

    obs_w = srv._obs_size
    flags = (
        (1 if finalists_only else 0)
        | (2 if combo_prefixes else 0)
        | (4 if allow_privileged else 0)
    )
    cfg_u64 = np.array([
        max(1, _as_int(worlds)),
        _as_int(top_k),
        max(0, _as_int(horizon)),
        56,
        max(0, _as_int(lethal_budget)),
        max(0, _as_int(stage1_worlds)),
        max(0, _as_int(stage2_keep)),
        obs_w,
        1 if srv._needs_masks else 0,
        flags,
    ], dtype=np.uint64)
    cfg_f32 = np.array([
        prior_coef, skip_prob, rollout_temp, blend_prev, min_cand_prob,
        close_margin, early_margin, evo_val, sevo_val,
    ], dtype=_DTYPE_F32)

    bw = _sn._battle_size // 8
    cache = getattr(teacher, "_m1_bufs", None)
    if (
        cache is None
        or cache[0] != bw
        or cache[1].shape[0] < n_worlds_buf
        or cache[2].shape[0] < max_slots
        or cache[3].size < u64_len
        or cache[4].size < f32_len
        or cache[5].size < max_rows * obs_w
        or (srv._needs_masks and cache[6].size < max_rows * ACTION_SIZE)
    ):
        prev = cache or (0, None, None, None, None, None, None)
        w_n = max(n_worlds_buf, prev[1].shape[0] if prev[0] == bw and prev[1] is not None else 0)
        s_n = max(max_slots, prev[2].shape[0] if prev[0] == bw and prev[2] is not None else 0)
        u_n = max(u64_len, prev[3].size if prev[3] is not None else 0)
        f_n = max(f32_len, prev[4].size if prev[4] is not None else 0)
        o_n = max(max_rows * obs_w, prev[5].size if prev[5] is not None else 0)
        m_n = max(max_rows * ACTION_SIZE if srv._needs_masks else 0, prev[6].size if prev[6] is not None else 0)
        cache = (
            bw,
            np.zeros((w_n, bw), np.uint64),
            np.zeros((s_n, bw), np.uint64),
            np.zeros(u_n, np.uint64),
            np.zeros(f_n, _DTYPE_F32),
            np.empty(o_n, _DTYPE_U8),
            np.empty(m_n, _DTYPE_U8),
        )
        teacher._m1_bufs = cache
    worlds_buf = cache[1][:n_worlds_buf]
    slots_buf = cache[2][:max_slots]
    state_u64 = cache[3][:u64_len]
    state_u64.fill(0)
    state_f32 = cache[4][:f32_len]
    state_f32.fill(0.0)
    obs_out = cache[5][:max_rows * obs_w]
    mask_out = cache[6][:max_rows * ACTION_SIZE] if srv._needs_masks else np.empty(0, _DTYPE_U8)
    step_info = np.zeros(4, np.uint64)
    burst_bits = teacher._burst_bits if teacher._burst_ids is not None else np.empty(0, np.uint64)

    session = srv._begin()
    try:
        _sn._invoke(
            _sn.LIB.swb_m1_prepare,
            lanes, seeds, teacher._belief_u64, teacher._belief_f64, burst_bits,
            cfg_u64, cfg_f32, worlds_buf, slots_buf, state_u64, state_f32,
            obs_out, mask_out, step_info,
        )
        while int(step_info[0]) == 1:
            n_rows = int(step_info[1])
            if unknown is not None and obs_w == OBS_V4_SIZE:
                _overlay_rows(unknown, obs_out, n_rows)
            out = srv._submit(
                obs_out[:n_rows * obs_w],
                mask_out[:n_rows * ACTION_SIZE] if srv._needs_masks else None,
                n_rows,
            )
            if out is None:
                session.finish()
                raise RuntimeError("M1 policy evaluation was interrupted")
            vals, logits = out
            _sn._invoke(
                _sn.LIB.swb_m1_step,
                vals, logits, cfg_u64, cfg_f32, worlds_buf, slots_buf,
                state_u64, state_f32, obs_out, mask_out, step_info,
            )
        if int(step_info[0]) != 2:
            raise RuntimeError(f"unexpected M1 state-machine status {int(step_info[0])}")
        session.finish()
    except BaseException:
        session.release()
        raise

    pos_out = np.zeros(n_pos * 7, np.uint64)
    cand_acts = np.zeros(n_pos * 32, np.uint64)
    cand_vals = np.zeros(n_pos * 32 * 3, _DTYPE_F32)
    _sn._invoke(_sn.LIB.swb_m1_finish, cfg_u64, cfg_f32, state_u64, state_f32, pos_out, cand_acts, cand_vals)

    results = []
    for pi in range(n_pos):
        p0 = pi * 7
        action = int(pos_out[p0])
        nc = int(pos_out[p0 + 1])
        lethal_worlds = int(pos_out[p0 + 2])
        w_cnt = int(pos_out[p0 + 3])
        skipped = bool(pos_out[p0 + 4])
        steps = int(pos_out[p0 + 5])
        gpu_rows = int(pos_out[p0 + 6])
        c_base = pi * 32
        v_base = pi * 32 * 3
        cands = [
            (
                int(cand_acts[c_base + ci]),
                float(cand_vals[v_base + ci * 3]),
                float(cand_vals[v_base + ci * 3 + 1]),
                float(cand_vals[v_base + ci * 3 + 2]),
            )
            for ci in range(nc)
        ]
        results.append((action, cands, lethal_worlds, w_cnt, skipped, steps, gpu_rows))
    return results


def m1_search_batch(
    teacher: Teacher,
    positions: list[tuple[str, int]],
    threads: int = 12,
    worlds: int = 8,
    top_k: int = 5,
    horizon: int = 3,
    prior_coef: float = 0.10,
    skip_prob: float = 0.97,
    rollout_temp: float = 0.15,
    lethal_budget: int = 1000,
    blend_prev: float = 0.25,
    min_cand_prob: float = 0.01,
    stage1_worlds: int = 3,
    stage2_keep: int = 2,
    close_margin: float = 0.08,
    early_margin: float = 0.0,
    evo_val: float = 0.18,
    sevo_val: float = 0.22,
    finalists_only: bool = False,
    combo_prefixes: bool = False,
):
    import swb_native as _sn
    if _sn._table is None:
        raise RuntimeError("call swb_core.load_bundle(path) first")
    if not teacher._is_public_belief:
        raise ValueError("public belief required (arch or pool)")
    _require_m1_net(teacher)
    _validate_m1_cfg(
        worlds=worlds, top_k=top_k, horizon=horizon, prior_coef=prior_coef,
        skip_prob=skip_prob, rollout_temp=rollout_temp, lethal_budget=lethal_budget,
        blend_prev=blend_prev, min_cand_prob=min_cand_prob, stage1_worlds=stage1_worlds,
        stage2_keep=stage2_keep, close_margin=close_margin, early_margin=early_margin,
        evo_val=evo_val, sevo_val=sevo_val,
    )
    if not hasattr(_sn.LIB, "swb_m1_prepare"):
        raise NotImplementedError("build lacks swb_m1_prepare (Wave 3 search-worlds ABI)")
    if not positions:
        return []
    n_pos = len(positions)
    lanes = np.zeros((n_pos, _sn._size // 8), np.uint64)
    seeds = np.zeros(n_pos, np.uint64)
    for i, (spec_text, seed) in enumerate(positions):
        g = _sn.live_position(spec_text)
        lanes[i] = g._state[0]
        seeds[i] = _sn._uint(_as_int(seed))
    return _run_m1(
        teacher, lanes, seeds, allow_privileged=False,
        worlds=worlds, top_k=top_k, horizon=horizon, prior_coef=prior_coef,
        skip_prob=skip_prob, rollout_temp=rollout_temp, lethal_budget=lethal_budget,
        blend_prev=blend_prev, min_cand_prob=min_cand_prob, stage1_worlds=stage1_worlds,
        stage2_keep=stage2_keep, close_margin=close_margin, early_margin=early_margin,
        evo_val=evo_val, sevo_val=sevo_val, finalists_only=finalists_only,
        combo_prefixes=combo_prefixes,
    )


def m1_search_game(
    teacher: Teacher,
    game,
    seed: int = 7,
    threads: int = 8,
    worlds: int = 8,
    top_k: int = 6,
    horizon: int = 3,
    prior_coef: float = 0.10,
    skip_prob: float = 0.999,
    rollout_temp: float = 0.15,
    lethal_budget: int = 1500,
    blend_prev: float = 0.25,
    min_cand_prob: float = 0.005,
    stage1_worlds: int = 3,
    stage2_keep: int = 2,
    close_margin: float = 0.08,
    early_margin: float = 0.0,
    evo_val: float = 0.18,
    sevo_val: float = 0.22,
    finalists_only: bool = False,
    combo_prefixes: bool = False,
):
    import swb_native as _sn
    if _sn._table is None:
        raise RuntimeError("call swb_core.load_bundle(path) first")
    dp = game.decision_player
    if dp != 0:
        raise ValueError(f"m1_search_game requires seat 0 as decision_player, got {dp}")
    _require_m1_net(teacher)
    _validate_m1_cfg(
        worlds=worlds, top_k=top_k, horizon=horizon, prior_coef=prior_coef,
        skip_prob=skip_prob, rollout_temp=rollout_temp, lethal_budget=lethal_budget,
        blend_prev=blend_prev, min_cand_prob=min_cand_prob, stage1_worlds=stage1_worlds,
        stage2_keep=stage2_keep, close_margin=close_margin, early_margin=early_margin,
        evo_val=evo_val, sevo_val=sevo_val,
    )
    if not hasattr(_sn.LIB, "swb_m1_prepare"):
        raise NotImplementedError("build lacks swb_m1_prepare (Wave 3 search-worlds ABI)")
    lanes = game._state.copy()
    seeds = np.array([_sn._uint(_as_int(seed))], np.uint64)
    return _run_m1(
        teacher, lanes, seeds, allow_privileged=True,
        worlds=worlds, top_k=top_k, horizon=horizon, prior_coef=prior_coef,
        skip_prob=skip_prob, rollout_temp=rollout_temp, lethal_budget=lethal_budget,
        blend_prev=blend_prev, min_cand_prob=min_cand_prob, stage1_worlds=stage1_worlds,
        stage2_keep=stage2_keep, close_margin=close_margin, early_margin=early_margin,
        evo_val=evo_val, sevo_val=sevo_val, finalists_only=finalists_only,
        combo_prefixes=combo_prefixes, unknown=game._unknown,
    )[0]


def _run_games(n: int, threads: int, play) -> list:
    workers = min(_as_int(threads), n)
    if workers <= 1:
        return [play(i) for i in range(n)]
    with ThreadPoolExecutor(workers, thread_name_prefix="swb-game") as pool:
        return list(pool.map(play, range(n)))


def _require_table():
    import swb_native as _sn
    if _sn._table is None:
        raise RuntimeError("call swb_core.load_bundle(path) first")
    return _sn


def _open_game(sn, spec):
    deck_a, class_a, deck_b, class_b, seed, first = spec
    return sn.new_game(deck_a, class_a, deck_b, class_b, seed, first)


def _play_one(sn, spec, sides: tuple[Teacher, Teacher]) -> dict[str, Any]:
    r = dict(winner=None, truncated=False, turns=0, decisions=[0, 0], think_us=[0, 0], lethal_worlds=[0, 0],
             reused=[0, 0], error=None)
    try:
        game = _open_game(sn, spec)
    except (ValueError, NotImplementedError) as exc:
        r["error"] = str(exc)
        return r
    k = _u64(_u64(spec[4]) * 0x2545F4914F6CDD1D)
    memory = _TurnMemory(), _TurnMemory()
    lines = _LineCache(), _LineCache()
    while not (game.terminated or game.truncated):
        if any(t._server is not None and t._server._failed for t in sides):
            r["error"] = "evaluation cancelled"
            break
        seat = game.decision_player
        side = sides[seat]
        visited = memory[seat].visit(game)
        k = _u64(k + _GOLDEN)
        started = time.perf_counter_ns()
        action = lines[seat].take(game) if side._cfg["reuse_lines"] else None
        if action is not None:
            r["reused"][seat] += 1
        else:
            info, fault = side._search(game, k ^ seat, visited, 1)
            if fault:
                r["error"] = "evaluation cancelled" if "Cancelled" in fault else fault
                break
            action = info["action"]
            r["lethal_worlds"][seat] += info["lethal_worlds"]
            lines[seat].store(game, info["line"] if info["all_lethal"] else (), action)
        r["think_us"][seat] += (time.perf_counter_ns() - started) // 1000
        r["decisions"][seat] += 1
        game.step(action)
    r.update(winner=game.winner, truncated=game.truncated, turns=game.turn)
    return r


def play_match(specs, a: Teacher, b: Teacher, threads: int):
    sn = _require_table()
    if not isinstance(a, Teacher) or not isinstance(b, Teacher):
        raise TypeError("expected Teacher instances")
    specs = list(specs)

    def play(i):
        try:
            return _play_one(sn, specs[i], (a, b))
        except Exception as exc:
            return dict(winner=None, truncated=False, turns=0, decisions=[0, 0], think_us=[0, 0],
                        lethal_worlds=[0, 0], reused=[0, 0], error=f"{type(exc).__name__}: {exc}")

    return _with_servers([a._server, b._server], lambda: _run_games(len(specs), threads, play))


_ROW_FIELDS = ("obs", "mask", "q_mask", "q", "action", "outcome", "value", "turn", "seat", "game", "teacher")
_ROW_TYPES = dict(obs=np.uint8, mask=np.uint8, q_mask=np.uint8, q=np.float32, action=np.uint8, outcome=np.int8,
                  value=np.float32, turn=np.uint8, seat=np.uint8, game=np.uint32, teacher=np.uint8)


def _generate_one(sn, index: int, spec, teachers: list[Teacher], seed: int):
    rows: list[tuple] = []
    try:
        game = _open_game(sn, spec)
    except (ValueError, NotImplementedError) as exc:
        return [], (-1, False, 0, str(exc))
    rng = _SplitMix(seed ^ 0xD1B54A32D192ED03)
    pick = rng.below(len(teachers)), rng.below(len(teachers))
    memory = _TurnMemory(), _TurnMemory()
    lines = _LineCache(), _LineCache()
    error = None
    while not (game.terminated or game.truncated):
        if any(t._server is not None and t._server._failed for t in teachers):
            error = "evaluation cancelled"
            break
        seat = game.decision_player
        side = teachers[pick[seat]]
        visited = memory[seat].visit(game)
        k = rng.next()
        action = lines[seat].take(game) if side._cfg["reuse_lines"] else None
        if action is None:
            info, fault = side._search(game, k, visited, 1)
            if fault:
                error = "evaluation cancelled" if "Cancelled" in fault else fault
                break
            action = info["action"]
            if not info["trivial"] and info["q"]:
                mask = np.frombuffer(game.mask(), np.uint8)
                # Unscored legal actions must never outrank a losing one.
                q = np.where(mask, -1.0, 0.0).astype(np.float32)
                scored = np.zeros(ACTION_SIZE, np.uint8)
                for a, v in info["q"]:
                    q[a] = min(max(v, -1.0), 1.0)
                    scored[a] = 1
                rows.append((np.frombuffer(game.observation(seat), np.uint8), mask, scored, q, action, 0, q[action],
                             min(game.turn, 255), seat, index, pick[seat]))
            lines[seat].store(game, info["line"] if info["all_lethal"] else (), action)
        game.step(action)
    winner = game.winner
    rows = [(*r[:5], 0 if winner is None else 1 if winner == r[8] else -1, *r[6:]) for r in rows]
    return rows, (-1 if winner is None else winner, game.truncated, game.turn, error)


def generate(specs, teachers: list[Teacher], threads: int, seed: int):
    sn = _require_table()
    teachers = list(teachers)
    if not teachers or len(teachers) > 256:
        raise ValueError("expected 1..=256 teachers")
    if any(not isinstance(t, Teacher) for t in teachers):
        raise TypeError("expected Teacher instances")
    specs = list(specs)
    base = _u64(_u64(seed) * _GOLDEN)

    def play(i):
        try:
            return _generate_one(sn, i, specs[i], teachers, base ^ _u64(i * 0xBF58476D1CE4E5B9))
        except Exception as exc:
            return [], (-1, False, 0, f"{type(exc).__name__}: {exc}")

    parts = _with_servers([t._server for t in teachers], lambda: _run_games(len(specs), threads, play))
    rows = [r for part, end in parts if not end[1] and end[3] is None for r in part]
    out: dict[str, Any] = {"n": len(rows)}
    for i, name in enumerate(_ROW_FIELDS):
        column = [r[i] for r in rows]
        wide = i < 4
        out[name] = (np.concatenate(column) if wide and column else np.array(column)).astype(_ROW_TYPES[name])
    out["results"] = [end for _, end in parts]
    return out
