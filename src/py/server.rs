//! Cross-game GPU batching for network leaf values and root policy priors.
//!
//! Search threads never call Python. A `NetEval` encodes its observations,
//! submits them to the shared `Server` queue and blocks; the Python thread
//! that started the work (`Server::serve`) drains every pending request into
//! one forward pass of up to `cap` rows (value and policy heads together),
//! scatters the results and wakes the submitters. Many games searching at
//! once therefore share large GPU batches with no lock contention.
//!
//! Outside `serve` (e.g. `Teacher.act` from Python) a request is evaluated
//! directly under the GIL.
//!
//! Python contract: `func(n)` reads `obs_buf[:n*OBS_SIZE]` (uint8) and writes
//! `val_buf[:n]` (float32, decider-relative, non-terminal in [-0.5, 0.5]) and
//! `logits_buf[:n*ACTION_SIZE]` (float32). Models that attend across actions
//! can additionally read `mask_buf[:n*ACTION_SIZE]` (uint8, in obs row order).

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use numpy::{PyArray1, PyArrayMethods};
use pyo3::exceptions::{PyFloatingPointError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;

use crate::env::ACTION_SIZE;
use crate::obs::{OBS_SIZE, OBS_V3_SIZE};

use crate::obs_v4::OBS_V4_SIZE;
use crate::search::rollout::PolicyLayout;
use crate::search::serve::PredictionServer;

/// Both sides write into flat shared arrays. Validate them before starting
/// workers that would otherwise block forever on a failed buffer borrow.
fn check_buffer<T: numpy::Element>(name: &str, buf: &Bound<'_, PyArray1<T>>) -> PyResult<usize> {
    let mut rw = buf.try_readwrite().map_err(|e| PyValueError::new_err(format!("{name} must be writable: {e}")))?;
    let flat = rw.as_slice_mut().map_err(|_| PyValueError::new_err(format!("{name} must be contiguous")))?;
    Ok(flat.len())
}

struct Request {
    obs: Vec<u8>,
    masks: Vec<u8>,
    n: usize,
    out: Mutex<Option<(Vec<f32>, Vec<f32>)>>,
    cv: Condvar,
}

#[derive(Default)]
struct Queue {
    reqs: Vec<Arc<Request>>,
    rows: usize,
    first_at: Option<Instant>,
    done: bool,
}

#[derive(Default, Clone, Copy)]
pub struct ServeStats {
    pub calls: u64,
    pub rows: u64,
    pub requests: u64,
    pub max_rows: u64,
}

pub struct Server {
    func: Py<PyAny>,
    obs: Py<PyArray1<u8>>,
    masks: Option<Py<PyArray1<u8>>>,
    val: Py<PyArray1<f32>>,
    logits: Option<Py<PyArray1<f32>>>,
    layout: PolicyLayout,
    cap: usize,
    min_rows: usize,
    max_wait: Duration,
    q: Mutex<Queue>,
    cv: Condvar,
    serving: AtomicBool,
    busy: AtomicBool,
    failed: AtomicBool,
    error: Mutex<Option<PyErr>>,
    direct: Mutex<()>,
    stats: Mutex<ServeStats>,
}

/// A server's shared buffers and error belong to one Python call. The
/// workers of that call can still submit concurrently. Never wait on another
/// call here: this thread holds the GIL and may itself be a callback.
pub(super) struct Session<'a>(&'a Server);

impl Session<'_> {
    pub(super) fn finish(self) -> PyResult<()> {
        let error = self.0.error.lock().unwrap_or_else(|e| e.into_inner()).take();
        error.map_or(Ok(()), Err)
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.0.serving.store(false, Ordering::Release);
        self.0.error.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.0.failed.store(false, Ordering::Release);
        self.0.busy.store(false, Ordering::Release);
    }
}

impl Server {
    pub(super) fn value_only(
        py: Python<'_>,
        func: Py<PyAny>,
        obs: Py<PyArray1<u8>>,
        val: Py<PyArray1<f32>>,
        obs_size: usize,
    ) -> PyResult<Server> {
        Self::with_buffers(py, func, obs, val, None, 1, 0, obs_size, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_buffers(
        py: Python<'_>,
        func: Py<PyAny>,
        obs: Py<PyArray1<u8>>,
        val: Py<PyArray1<f32>>,
        logits: Option<Py<PyArray1<f32>>>,
        min_rows: usize,
        max_wait_us: u64,
        obs_size: usize,
        masks: Option<Py<PyArray1<u8>>>,
    ) -> PyResult<Server> {
        if !func.bind(py).is_callable() {
            return Err(PyValueError::new_err("evaluation callback must be callable"));
        }
        let layout = PolicyLayout::from_width(obs_size).ok_or_else(|| {
            PyValueError::new_err(format!(
                "NetServer obs_size must be {OBS_SIZE}, {OBS_V3_SIZE} or {OBS_V4_SIZE}, got {obs_size}"
            ))
        })?;
        // Check *all* pairs even when the optional mask isn't supplied. For
        // example a value view into logits can silently overwrite a score.
        let cap = {
            let mut cap = check_buffer("obs_buf", obs.bind(py))? / obs_size;
            let _obs = obs.bind(py).try_readwrite()?;
            cap = cap.min(check_buffer("val_buf", val.bind(py))?);
            let _val = val.bind(py).try_readwrite()?;
            if let Some(buf) = &logits {
                cap = cap.min(check_buffer("logits_buf", buf.bind(py))? / ACTION_SIZE);
            }
            let _logits = logits.as_ref().map(|buf| buf.bind(py).try_readwrite()).transpose()?;
            if let Some(mask) = &masks {
                cap = cap.min(check_buffer("mask_buf", mask.bind(py))? / ACTION_SIZE);
            }
            cap
        };
        if cap == 0 {
            return Err(pyo3::exceptions::PyValueError::new_err("buffers too small"));
        }
        Ok(Server {
            func,
            obs,
            masks,
            val,
            logits,
            layout,
            cap,
            min_rows: min_rows.clamp(1, cap),
            max_wait: Duration::from_micros(max_wait_us),
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            serving: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            error: Mutex::new(None),
            direct: Mutex::new(()),
            stats: Mutex::new(ServeStats::default()),
        })
    }

    pub(super) fn has_policy(&self) -> bool {
        self.logits.is_some()
    }

    pub(super) fn needs_masks(&self) -> bool {
        self.masks.is_some()
    }

    pub(super) fn begin(&self) -> PyResult<Session<'_>> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err(PyRuntimeError::new_err("evaluation server already in use"));
        }
        Ok(Session(self))
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub fn stats(&self) -> ServeStats {
        *self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Values and logits (`n * ACTION_SIZE`) for `n` encoded observations.
    pub(crate) fn submit(&self, obs: Vec<u8>, masks: Vec<u8>, n: usize) -> Option<(Vec<f32>, Vec<f32>)> {
        if self.failed() {
            return None;
        }
        let req = Arc::new(Request { obs, masks, n, out: Mutex::new(None), cv: Condvar::new() });
        if !self.serving.load(Ordering::Acquire) {
            let _g = self.direct.lock().unwrap_or_else(|e| e.into_inner());
            Python::with_gil(|py| self.run(py, std::slice::from_ref(&req)));
        } else {
            {
                let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
                q.rows += n;
                q.first_at.get_or_insert_with(Instant::now);
                q.reqs.push(req.clone());
            }
            self.cv.notify_one();
        }
        let mut out = req.out.lock().unwrap_or_else(|e| e.into_inner());
        while out.is_none() {
            out = req.cv.wait(out).unwrap_or_else(|e| e.into_inner());
        }
        if self.failed() {
            None
        } else {
            out.take()
        }
    }

    /// Next batch of requests; `None` once the work is done and drained.
    fn next_batch(&self) -> Option<Vec<Arc<Request>>> {
        let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !q.reqs.is_empty() {
                let waited = q.first_at.map_or(self.max_wait, |t| t.elapsed());
                if q.rows >= self.min_rows || waited >= self.max_wait || q.done {
                    q.rows = 0;
                    q.first_at = None;
                    return Some(std::mem::take(&mut q.reqs));
                }
                q = self.cv.wait_timeout(q, self.max_wait - waited).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            if q.done {
                return None;
            }
            q = self.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn fail(&self, error: PyErr) {
        let mut first = self.error.lock().unwrap_or_else(|e| e.into_inner());
        if first.is_none() {
            *first = Some(error);
        }
        self.failed.store(true, Ordering::Release);
    }

    /// Complete every waiter even if a callback or a buffer operation fails.
    /// On failure submitters see None; only the owning Python call takes the
    /// original exception. No part of a failed batch can be returned as data.
    fn run(&self, py: Python<'_>, reqs: &[Arc<Request>]) {
        let mut res = Vec::new();
        if !self.failed() {
            if let Err(err) = self.evaluate(py, reqs, &mut res) {
                self.fail(err);
            }
        }
        let mut outputs = res.into_iter();
        for r in reqs {
            *r.out.lock().unwrap_or_else(|e| e.into_inner()) = Some(outputs.next().unwrap_or_default());
            r.cv.notify_one();
        }
    }

    fn evaluate(&self, py: Python<'_>, reqs: &[Arc<Request>], res: &mut Vec<(Vec<f32>, Vec<f32>)>) -> PyResult<()> {
        let actions = if self.has_policy() { ACTION_SIZE } else { 0 };
        let width = self.layout.width();
        res.extend(reqs.iter().map(|r| (vec![0f32; r.n], vec![0f32; r.n * actions])));
        // Fast path: single request fitting in one forward chunk (100% of M1 steps).
        if reqs.len() == 1 && reqs[0].n <= self.cap {
            let req = &reqs[0];
            let n = req.n;
            {
                let mut rw = self.obs.bind(py).try_readwrite()?;
                let buf = rw.as_slice_mut()?;
                if buf.len() < n * width {
                    return Err(PyValueError::new_err("obs_buf shrank during evaluation"));
                }
                buf[..n * width].copy_from_slice(&req.obs[..n * width]);
                if let Some(mask_arr) = &self.masks {
                    let mut mask_rw = mask_arr.bind(py).try_readwrite()?;
                    let masks = mask_rw.as_slice_mut()?;
                    if masks.len() < n * ACTION_SIZE {
                        return Err(PyValueError::new_err("mask_buf shrank during evaluation"));
                    }
                    let src_mask = req
                        .masks
                        .get(..n * ACTION_SIZE)
                        .ok_or_else(|| PyValueError::new_err("network request missing legal mask"))?;
                    masks[..n * ACTION_SIZE].copy_from_slice(src_mask);
                }
                let mut values = self.val.bind(py).try_readwrite()?;
                values
                    .as_slice_mut()?
                    .get_mut(..n)
                    .ok_or_else(|| PyValueError::new_err("val_buf shrank during evaluation"))?
                    .fill(f32::NAN);
                if let Some(l) = &self.logits {
                    let mut logits = l.bind(py).try_readwrite()?;
                    logits
                        .as_slice_mut()?
                        .get_mut(..n * actions)
                        .ok_or_else(|| PyValueError::new_err("logits_buf shrank during evaluation"))?
                        .fill(f32::NAN);
                }
            }
            self.func.call1(py, (n,))?;
            let vro = self.val.bind(py).try_readonly()?;
            let vals = vro.as_slice()?.get(..n).ok_or_else(|| PyValueError::new_err("val_buf shrank during evaluation"))?;
            if vals.iter().any(|v| !v.is_finite()) {
                return Err(PyFloatingPointError::new_err("non-finite value in val_buf"));
            }
            res[0].0.copy_from_slice(vals);
            if let Some(l) = &self.logits {
                let lro = l.bind(py).try_readonly()?;
                let lg = lro
                    .as_slice()?
                    .get(..n * actions)
                    .ok_or_else(|| PyValueError::new_err("logits_buf shrank during evaluation"))?;
                if lg.iter().any(|v| !v.is_finite()) {
                    return Err(PyFloatingPointError::new_err("non-finite value in logits_buf"));
                }
                res[0].1.copy_from_slice(lg);
            }
            let mut s = self.stats.lock().unwrap_or_else(|e| e.into_inner());
            s.calls += 1;
            s.rows += n as u64;
            s.requests += 1;
            s.max_rows = s.max_rows.max(n as u64);
            return Ok(());
        }
        let rows: Vec<(usize, usize)> = reqs.iter().enumerate().flat_map(|(i, r)| (0..r.n).map(move |j| (i, j))).collect();
        let mut calls = 0u64;
        let mut max_rows = 0u64;
        for chunk in rows.chunks(self.cap) {
            let n = chunk.len();
            {
                let mut rw = self.obs.bind(py).try_readwrite()?;
                let buf = rw.as_slice_mut()?;
                if buf.len() < n * self.layout.width() {
                    return Err(PyValueError::new_err("obs_buf shrank during evaluation"));
                }
                let mut mask_rw = self.masks.as_ref().map(|m| m.bind(py).try_readwrite()).transpose()?;
                let mut masks = mask_rw.as_mut().map(|m| m.as_slice_mut()).transpose()?;
                if masks.as_ref().is_some_and(|m| m.len() < n * ACTION_SIZE) {
                    return Err(PyValueError::new_err("mask_buf shrank during evaluation"));
                }
                for (k, &(i, j)) in chunk.iter().enumerate() {
                    let src = &reqs[i].obs[j * self.layout.width()..(j + 1) * self.layout.width()];
                    buf[k * self.layout.width()..(k + 1) * self.layout.width()].copy_from_slice(src);
                    if let Some(mask) = masks.as_mut() {
                        let row = reqs[i]
                            .masks
                            .get(j * ACTION_SIZE..(j + 1) * ACTION_SIZE)
                            .ok_or_else(|| PyValueError::new_err("network request missing legal mask"))?;
                        mask[k * ACTION_SIZE..(k + 1) * ACTION_SIZE].copy_from_slice(row);
                    }
                }
                // A missed write must not reuse a finite prediction from
                // another request. Only mark this chunk; drop all borrows
                // before calling Python and check both lengths again after.
                let mut values = self.val.bind(py).try_readwrite()?;
                values
                    .as_slice_mut()?
                    .get_mut(..n)
                    .ok_or_else(|| PyValueError::new_err("val_buf shrank during evaluation"))?
                    .fill(f32::NAN);
                if let Some(l) = &self.logits {
                    let mut logits = l.bind(py).try_readwrite()?;
                    logits
                        .as_slice_mut()?
                        .get_mut(..n * actions)
                        .ok_or_else(|| PyValueError::new_err("logits_buf shrank during evaluation"))?
                        .fill(f32::NAN);
                }
            }
            calls += 1;
            max_rows = max_rows.max(n as u64);
            self.func.call1(py, (n,))?;
            let vro = self.val.bind(py).try_readonly()?;
            let vals = vro.as_slice()?.get(..n).ok_or_else(|| PyValueError::new_err("val_buf shrank during evaluation"))?;
            if vals.iter().any(|v| !v.is_finite()) {
                return Err(PyFloatingPointError::new_err("non-finite value in val_buf"));
            }
            for (k, &(i, j)) in chunk.iter().enumerate() {
                res[i].0[j] = vals[k];
            }
            if let Some(l) = &self.logits {
                let lro = l.bind(py).try_readonly()?;
                let lg = lro
                    .as_slice()?
                    .get(..n * actions)
                    .ok_or_else(|| PyValueError::new_err("logits_buf shrank during evaluation"))?;
                if lg.iter().any(|v| !v.is_finite()) {
                    return Err(PyFloatingPointError::new_err("non-finite value in logits_buf"));
                }
                for (k, &(i, j)) in chunk.iter().enumerate() {
                    res[i].1[j * actions..(j + 1) * actions].copy_from_slice(&lg[k * actions..(k + 1) * actions]);
                }
            }
        }
        let mut s = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        s.calls += calls;
        s.rows += rows.len() as u64;
        s.requests += reqs.len() as u64;
        s.max_rows = s.max_rows.max(max_rows);
        Ok(())
    }

    /// Runs single-submitter `work` directly without spawning a scoped OS thread
    /// or waiting on `min_rows`/`max_wait`: releases the GIL for Rust compute and
    /// acquires the GIL synchronously only during `func(n)`.
    pub fn serve_direct<R: Send>(&self, py: Python<'_>, work: impl FnOnce() -> R + Send) -> PyResult<R> {
        let session = self.begin()?;
        self.serving.store(false, Ordering::Release);
        let result = py.allow_threads(|| catch_unwind(AssertUnwindSafe(work)));
        session.finish()?;
        Ok(result.unwrap_or_else(|e| resume_unwind(e)))
    }

    /// Runs `work` on a scoped thread while this (Python) thread serves its
    /// network requests in batches. The GIL is released while waiting.
    pub fn serve<R: Send>(&self, py: Python<'_>, work: impl FnOnce() -> R + Send) -> PyResult<R> {
        let session = self.begin()?;
        {
            let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
            q.done = false;
        }
        self.serving.store(true, Ordering::Release);
        let result = std::thread::scope(|s| {
            let h = s.spawn(|| {
                let r = catch_unwind(AssertUnwindSafe(work));
                self.q.lock().unwrap_or_else(|e| e.into_inner()).done = true;
                self.cv.notify_all();
                r
            });
            while let Some(batch) = py.allow_threads(|| self.next_batch()) {
                self.run(py, &batch);
            }
            h.join().unwrap_or_else(|e| resume_unwind(e))
        });
        session.finish()?;
        Ok(result.unwrap_or_else(|e| resume_unwind(e)))
    }
}

impl crate::search::rollout::RolloutPolicy for Server {
    fn layout(&self) -> crate::search::rollout::PolicyLayout {
        self.layout
    }

    fn needs_masks(&self) -> bool {
        Server::needs_masks(self)
    }

    fn evaluate(&self, batch: crate::search::rollout::PolicyBatch) -> Result<crate::search::rollout::Predictions, String> {
        let (values, logits) = self
            .submit(batch.observations, batch.masks, batch.rows)
            .ok_or_else(|| "M1 policy evaluation was interrupted".to_owned())?;
        Ok(crate::search::rollout::Predictions { values, logits })
    }
}

impl PredictionServer for Server {
    fn has_policy(&self) -> bool {
        self.has_policy()
    }
    fn failed(&self) -> bool {
        self.failed()
    }
    fn submit(&self, obs: Vec<u8>, masks: Vec<u8>, n: usize) -> Option<(Vec<f32>, Vec<f32>)> {
        self.submit(obs, masks, n)
    }
    fn encoding_failed(&self, reason: String) {
        self.fail(PyRuntimeError::new_err(reason));
    }
}
