//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

use std::{sync::Arc, time::Duration};
use web_time::{SystemTime, UNIX_EPOCH};
use colored::Colorize;
use imbl::Vector;
use rustc_hash::{FxHashMap, FxHashSet};
use crate::{model::{DataRef, Field, Func, Graph, NodeRef, Profile, SId}, runtime::{instruction::Instruction, instructions::{call::FuncCall, Base}, proc::{ProcRes, Process}, Error, Val, Waker, wake_id}};

#[cfg(feature = "tokio")]
use parking_lot::RwLock;

#[cfg(feature = "tokio")]
use lazy_static::lazy_static;
#[cfg(feature = "tokio")]
lazy_static! {
    static ref TOKIO_RUNTIME: Arc<std::sync::Mutex<Option<tokio::runtime::Runtime>>> = Arc::new(std::sync::Mutex::new(None));
    static ref TOKIO_HANDLE_OVERRIDE: Arc<RwLock<Option<tokio::runtime::Handle>>> = Arc::new(RwLock::new(None));
}


#[derive(Clone, Default, Debug)]
/// A host call's controls, given to the call's runtime (`Runtime::stop`). `stop()` it from anywhere, any thread: the
/// call's processes end at their next step (their streams close with them), and the call's result is void. Cheap to
/// check, so the runtime looks at it every pass. Made `with_limit`, the call gets its own time limit in place of the
/// document's max execution time (Ex. an agent's loop that runs for many minutes).
pub struct CallToken {
    stopped: Arc<std::sync::atomic::AtomicBool>,
    limit: Option<Option<web_time::Duration>>,
}
impl CallToken {
    /// A token whose call has this time limit in place of the document's (None: no limit).
    pub fn with_limit(limit: Option<web_time::Duration>) -> Self {
        Self { stopped: Default::default(), limit: Some(limit) }
    }

    /// The call's own time limit, if it has one: Some(None) is no limit, None is the document's.
    pub fn limit(&self) -> Option<Option<web_time::Duration>> {
        self.limit
    }

    /// Stop the call. Returns false if it was already stopped.
    pub fn stop(&self) -> bool {
        !self.stopped.swap(true, std::sync::atomic::Ordering::SeqCst)
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// What a runtime's sleeping processes wait on (`Runtime::waits`), for a host that sleeps until one of them wakes.
#[derive(Debug, Default, Clone)]
pub struct Waits {
    /// The IDs of the wake references they sleep on (`wake_id`): `wake` tells the host's hook (`set_wake_hook`).
    pub ids: Vec<usize>,
    /// How long until the soonest wake time (Ex. a `sleep`, or a process's time limit), or None without one.
    pub wake_in: Option<Duration>,
    /// Whether one is already awake: step again now.
    pub ready: bool,
}


/// Runtime.
pub struct Runtime {
    running: Vec<Process>, // TODO: split into high-priority and low-priority based on size to minimize mean running time?
    waiting: FxHashMap<SId, Process>,
    pub done: FxHashMap<SId, Process>,
    pub errored: FxHashMap<SId, Process>,

    sleeping: FxHashMap<SId, Process>,
    wakers: Vec<Waker>,

    pub done_callback: Option<Box<dyn FnMut(&Graph, &Process)->bool + Send>>,
    pub err_callback: Option<Box<dyn FnMut(&Graph, &Process)->bool + Send>>,

    /// This runtime's token: every process it runs holds it (`ProcEnv::alive`), so what they leave in the graph is
    /// known to be abandoned once the runtime is dropped.
    alive: std::sync::Arc<()>,

    /// Stops this runtime's processes from outside (a host call that can be cancelled).
    pub stop: Option<CallToken>,

    /// How long a process runs in one step before handing control back, however busy it is (None: until it's done or
    /// waits). The JavaScript host's tasks have one: its event loop runs between steps, so `exit(id)` can stop a busy
    /// loop and the page doesn't freeze.
    pub slice: Option<web_time::Duration>,

    #[cfg(feature = "tokio")]
    /// Optional tokio runtime handle (default exists, but still optional for flexibility & best practice in lib development).
    /// Processes can use this handle to spawn background tasks (ex. HTTP, Database Ops, etc.).
    pub tokio_runtime: Option<tokio::runtime::Handle>,
}
#[cfg(feature = "tokio")]
impl Default for Runtime {
    fn default() -> Self {
        let mut rt = Self {
            running: Default::default(),
            waiting: Default::default(),
            done: Default::default(),
            errored: Default::default(),
            sleeping: Default::default(),
            wakers: Default::default(),
            done_callback: Default::default(),
            err_callback: Default::default(),
            tokio_runtime: Default::default(),
            alive: Default::default(),
            stop: None,
            slice: None,
        };

        // all Stof runtimes share the same background tokio runtime (thread pool)
        // check to see if there has been a tokio runtime handle given to us
        let tokio_runtime_handle = TOKIO_HANDLE_OVERRIDE.read();
        if let Some(handle) = &*tokio_runtime_handle {
            rt.tokio_runtime = Some(handle.clone());
        } else {
            // lazily create our own new tokio runtime if needed with defaults
            let mut tokio_runtime = TOKIO_RUNTIME.lock().unwrap();
            if let Some(tokio_runtime) = &*tokio_runtime {
                rt.tokio_runtime = Some(tokio_runtime.handle().clone());
            } else {
                let trt = tokio::runtime::Runtime::new().expect("failed to create tokio runtime");
                rt.tokio_runtime = Some(trt.handle().clone());
                *tokio_runtime = Some(trt);
            }
        }
        rt
    }
}
#[cfg(not(feature = "tokio"))]
impl Default for Runtime {
    fn default() -> Self {
        Self {
            running: Default::default(),
            waiting: Default::default(),
            done: Default::default(),
            errored: Default::default(),
            sleeping: Default::default(),
            wakers: Default::default(),
            done_callback: Default::default(),
            err_callback: Default::default(),
            alive: Default::default(),
            stop: None,
            slice: None,
        }
    }
}
impl Runtime {
    /// Whether a process has run past its time limit.
    fn overdue(proc: &Process) -> bool {
        match (&proc.env.max_execution_time, &proc.env.start_time) {
            (Some(max), Some(start)) => &start.elapsed() > max,
            _ => false,
        }
    }

    /// What this runtime's sleeping processes wait on (see `Waits`).
    pub fn waits(&self) -> Waits {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let mut waits = Waits::default();
        for waker in &self.wakers {
            if waker.woken(&now) { waits.ready = true; }
            if let Some(at) = &waker.at {
                let left = at.saturating_sub(now);
                if waits.wake_in.is_none_or(|soonest| left < soonest) { waits.wake_in = Some(left); }
            } else {
                waits.ids.push(wake_id(&waker.with));
            }
        }
        // a time limit ends a process that sleeps or waits past it, at a step: one is due then
        for proc in self.sleeping.values().chain(self.waiting.values()) {
            if let (Some(max), Some(start)) = (&proc.env.max_execution_time, &proc.env.start_time) {
                let left = max.saturating_sub(start.elapsed());
                if waits.wake_in.is_none_or(|soonest| left < soonest) { waits.wake_in = Some(left); }
            }
        }
        waits
    }

    /// A call that returned (its process is done, and it wasn't stopped) leaves the streams it opened open, for
    /// later calls to read (Ex. `ai.forward`, then `ai.forward_next`). Those of a call that failed or was stopped
    /// close with it.
    fn release_streams(&self, graph: &mut Graph, pid: &SId) {
        #[cfg(feature = "http")]
        if self.done.contains_key(pid) && !self.stop.as_ref().is_some_and(|stop| stop.stopped()) {
            graph.http_streams.release(&self.alive);
        }
        #[cfg(not(feature = "http"))]
        let _ = (graph, pid);
    }

    #[inline]
    /// Push a process to this runtime.
    pub fn push_running_proc(&mut self, mut proc: Process, graph: &mut Graph) -> SId {
        let id = proc.env.pid.clone();
        
        // make sure the process has a self
        if proc.env.self_stack.is_empty() {
            proc.env.self_stack.push(graph.ensure_main_root());
        }
        #[cfg(feature = "http")]
        graph.http_streams.prune(); // streams left by calls that are over
        proc.env.max_execution_time = graph.max_execution_time; // the host's limits
        if let Some(limit) = self.stop.as_ref().and_then(|stop| stop.limit()) {
            proc.env.max_execution_time = limit; // the call's own
        }
        proc.env.max_memory = graph.max_memory;
        proc.env.alive = self.alive.clone();
        proc.env.stop = self.stop.clone();
        
        self.running.push(proc);
        id
    }

    #[inline]
    /// Remove a process from running and return it (None if it isn't running: Ex. exit(..) on a process that's
    /// already done, or the same process twice).
    fn remove_running(&mut self, id: &SId) -> Option<Process> {
        let i = self.running.iter().position(|proc| &proc.env.pid == id)?;
        Some(self.running.swap_remove(i))
    }

    #[inline(always)]
    /// Move from running to done.
    fn move_running_to_done(&mut self, graph: &Graph, id: &SId) {
        let Some(proc) = self.remove_running(id) else { return };
        if let Some(cb) = &mut self.done_callback {
            if cb(graph, &proc) {
                self.done.insert(id.clone(), proc);
            } else {
                self.errored.insert(id.clone(), proc);
            }
        } else {
            self.done.insert(id.clone(), proc);
        }
    }

    #[inline(always)]
    /// Move from running to waiting.
    fn move_running_to_waiting(&mut self, id: &SId) {
        let Some(proc) = self.remove_running(id) else { return };
        self.waiting.insert(id.clone(), proc);
    }

    #[inline(always)]
    /// Move from running to errored.
    fn move_running_to_error(&mut self, graph: &Graph, id: &SId) {
        let Some(proc) = self.remove_running(id) else { return };
        if let Some(cb) = &mut self.err_callback {
            if cb(graph, &proc) {
                self.errored.insert(id.clone(), proc);
            } else {
                self.done.insert(id.clone(), proc);
            }
        } else {
            self.errored.insert(id.clone(), proc);
        }
    }

    #[inline(always)]
    /// Move from running to sleeping.
    fn move_running_to_sleeping(&mut self, id: &SId) {
        let Some(proc) = self.remove_running(id) else { return };
        self.sleeping.insert(id.clone(), proc);
    }

    /// Waiting processes whose promise can't resolve: its process isn't running, waiting, sleeping, or finished (Ex.
    /// it was awaited already, or it's from another call). Checked only when nothing is running, so busy steps pay
    /// nothing; a lost await is found as soon as the rest of the call is waiting too (when it would hang).
    fn lost_waits(&self) -> Vec<SId> {
        if !self.running.is_empty() || self.waiting.is_empty() { return Vec::new(); }
        self.waiting.iter()
            .filter(|(_, proc)| proc.waiting.as_ref().is_some_and(|wait_id| {
                !self.done.contains_key(wait_id) && !self.errored.contains_key(wait_id) && !self.waiting.contains_key(wait_id) && !self.sleeping.contains_key(wait_id)
            }))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Stop this runtime's processes from outside with this token (the ones running now too), and give them its time
    /// limit if it has one.
    pub fn set_stop(&mut self, stop: CallToken) {
        for proc in self.running.iter_mut() {
            if let Some(limit) = stop.limit() { proc.env.max_execution_time = limit; }
            proc.env.stop = Some(stop.clone());
        }
        self.stop = Some(stop);
    }

    /// Has this runtime's call been stopped (`CallToken`)? Then every process ends now, without a result.
    fn stopped(&mut self) -> bool {
        if !self.stop.as_ref().is_some_and(|stop| stop.stopped()) { return false; }
        let mut ended: Vec<Process> = self.running.drain(..).collect();
        ended.extend(self.waiting.drain().map(|(_, proc)| proc));
        ended.extend(self.sleeping.drain().map(|(_, proc)| proc));
        self.wakers.clear();
        for mut proc in ended {
            proc.result = None;
            self.done.insert(proc.env.pid.clone(), proc);
        }
        true
    }

    /// Run to completion.
    pub fn run_to_complete(&mut self, graph: &mut Graph) {
        let mut to_done = Vec::new();
        let mut to_wait = Vec::new();
        let mut to_err = Vec::new();
        let mut to_run = Vec::new();
        let mut to_spawn = Vec::new();
        let mut to_sleep = Vec::new();
        let mut to_exit = Vec::new();
        while !self.running.is_empty() || !self.sleeping.is_empty() {
            if self.stopped() { break; }
            // Check to see if any sleeping processes need to be woken up first
            if !self.sleeping.is_empty() {
                let mut to_wake = Vec::new();
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                self.wakers.retain(|waker| {
                    let woken = waker.woken(&now);
                    if woken { to_wake.push(waker.pid.clone()); }
                    !woken
                });
                for id in to_wake {
                    if let Some(mut proc) = self.sleeping.remove(&id) {
                        // past its time limit, it fails as it wakes (a late wake, Ex. a coarse timer, doesn't let it finish)
                        if Self::overdue(&proc) {
                            proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                        }
                        self.running.push(proc);
                    }
                }
            }

            // any limit < 1 will progress the process as much as possible per process until yield
            // kept at 0 for now, but might change with future optimization or priority scheduling
            let limit: i32 = 0;
            let yield_enabled = !self.sleeping.is_empty() || self.running.len() > 1;
            /* if !self.sleeping.is_empty() || self.running.len() > 1 {
                let len = (self.sleeping.len() + self.running.len()) as i32;
                limit = i32::max(10, 500 / len);
            } */

            for proc in self.running.iter_mut() {

                #[cfg(feature = "tokio")]
                {
                    // make sure each process has a handle to the correct runtime if needed
                    if self.tokio_runtime.is_some() {
                        proc.env.tokio_runtime = self.tokio_runtime.clone();
                    } else {
                        proc.env.tokio_runtime = None;
                    }
                }

                proc.env.yield_enabled = yield_enabled;
                proc.env.yield_by = self.slice.map(|slice| web_time::Instant::now() + slice);
                match proc.progress(graph, limit) {
                    Ok(state) => {
                        match state {
                            ProcRes::Exit(pid) => {
                                if let Some(pid) = pid {
                                    to_exit.push(pid);
                                } else {
                                    to_exit.push(proc.env.pid.clone());
                                }
                            },
                            ProcRes::Wait(pid) => {
                                proc.waiting = Some(pid);
                                to_wait.push(proc.env.pid.clone());
                            },
                            ProcRes::Sleep(wref) => {
                                to_sleep.push((proc.env.pid.clone(), proc.waker_ref(wref)));
                            },
                            ProcRes::SleepFor(dur) => {
                                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                                to_sleep.push((proc.env.pid.clone(), proc.waker_time(now + dur)));
                            },
                            ProcRes::Trace(n) => {
                                let trace = proc.trace(&graph, n);
                                if !graph.quiet { println!("{trace}"); }
                            },
                            ProcRes::Peek(n) => {
                                let trace = proc.peek(&graph, n);
                                if !graph.quiet { println!("{trace}"); }
                            },
                            ProcRes::More => {
                                if let Some(spawn) = proc.env.spawn.take() {
                                    // this is only set via the Spawn instruction, which creates a new PID each time
                                    // therefore, don't have to worry about collisions here
                                    to_spawn.push(spawn);
                                }
                            },
                            ProcRes::Done => {
                                if let Some(var) = proc.env.stack.pop() {
                                    proc.result = Some(var);
                                }
                                to_done.push(proc.env.pid.clone());
                            },
                        }
                    },
                    Err(error) => {
                        proc.error = Some(error);
                        to_err.push(proc.env.pid.clone());
                    }
                }
            }

            if !to_done.is_empty() {
                for id in to_done.drain(..) {
                    self.move_running_to_done(&graph, &id);
                }
            }

            if !to_wait.is_empty() {
                for id in to_wait.drain(..) {
                    self.move_running_to_waiting(&id);
                }
            }

            if !to_err.is_empty() {
                for id in to_err.drain(..) {
                    self.move_running_to_error(&graph, &id);
                }
            }

            if !to_spawn.is_empty() {
                for proc in to_spawn.drain(..) {
                    self.push_running_proc(*proc, graph);
                }
            }

            if !to_sleep.is_empty() {
                for (id, waker) in to_sleep.drain(..) {
                    self.move_running_to_sleeping(&id);
                    self.wakers.push(waker);
                }
            }

            let lost = self.lost_waits();
            for (id, waiting_proc) in &mut self.waiting {
                if let Some(wait_id) = &waiting_proc.waiting {
                    if lost.contains(id) {
                        // it would wait forever: fail the await instead, so the process can handle it
                        waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::PromiseLost)))]);
                        to_run.push(id.clone());
                    } else if let Some(done_proc) = self.done.remove(wait_id) {
                        // If the completed process has a result, push that to the waiting processes stack
                        if let Some(res) = done_proc.result {
                            waiting_proc.env.stack.push(res);
                        }
                        to_run.push(id.clone());
                    } else if let Some(error_proc) = self.errored.remove(wait_id) {
                        // Propagate the error back to the awaiting process, so that it can optionally handle it itself.
                        // Nothing is printed here: a caught error is handled, and one nobody catches is reported with
                        // where it started (its frames go along).
                        let frames = error_proc.error_frames(&graph).iter().map(|frame| format!("{}{}", frame.path, frame.place())).collect();
                        if let Some(error) = error_proc.error {
                            waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::AwaitError(Box::new(error), frames))))]);
                        }
                        to_run.push(id.clone());
                    } else if let Some(max) = &waiting_proc.env.max_execution_time {
                        if let Some(start) = &waiting_proc.env.start_time {
                            if &start.elapsed() > max {
                                // If the waiting process has outlived its ttl, then error
                                waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                                to_run.push(id.clone());
                            }
                        }
                    }
                }
            }

            for (id, sleeping_proc) in &mut self.sleeping {
                if let Some(max) = &sleeping_proc.env.max_execution_time {
                    if let Some(start) = &sleeping_proc.env.start_time {
                        if &start.elapsed() > max {
                            // If the sleeping process has outlived its ttl, then error
                            sleeping_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                            to_run.push(id.clone());
                        }
                    }
                }
            }

            if !to_run.is_empty() {
                for id in to_run.drain(..) {
                    if let Some(mut proc) = self.waiting.remove(&id) {
                        proc.waiting = None;
                        self.running.push(proc);
                    } else if let Some(mut proc) = self.sleeping.remove(&id) {
                        proc.waiting = None;
                        self.running.push(proc);
                    }
                }
            }

            if !to_exit.is_empty() {
                for id in to_exit.drain(..) {
                    if let Some(proc) = self.waiting.remove(&id) {
                        if let Some(cb) = &mut self.done_callback {
                            if cb(graph, &proc) {
                                self.done.insert(id, proc);
                            } else {
                                self.errored.insert(id, proc);
                            }
                        } else {
                            self.done.insert(id, proc);
                        }
                    } else if let Some(proc) = self.sleeping.remove(&id) {
                        if let Some(cb) = &mut self.done_callback {
                            if cb(graph, &proc) {
                                self.done.insert(id, proc);
                            } else {
                                self.errored.insert(id, proc);
                            }
                        } else {
                            self.done.insert(id, proc);
                        }
                    } else {
                        self.move_running_to_done(graph, &id);
                    }
                }
            }
        }
    }

    /// Clear this runtime completely.
    pub fn clear(&mut self) {
        self.running.clear();
        self.waiting.clear();
        self.done.clear();
        self.errored.clear();
    }


    /*****************************************************************************
     * Singular & asynchronous.
     *****************************************************************************/
    
    /// Run a single step of this runtime.
    /// Returns true if there is another step to run.
    /// N.B: Do not alter this function - change run_to_complete and copy changes here.
    /// Make sure the limit is greater than 0 so that the step yields before complete if only one proc.
    pub fn run_single_step(&mut self, graph: &mut Graph) -> bool {
        let mut to_done = Vec::new();
        let mut to_wait = Vec::new();
        let mut to_err = Vec::new();
        let mut to_run = Vec::new();
        let mut to_spawn = Vec::new();
        let mut to_sleep = Vec::new();
        let mut to_exit = Vec::new();
        if self.stopped() { return false; }
        if !self.running.is_empty() || !self.sleeping.is_empty() {
            // Check to see if any sleeping processes need to be woken up first
            if !self.sleeping.is_empty() {
                let mut to_wake = Vec::new();
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                self.wakers.retain(|waker| {
                    let woken = waker.woken(&now);
                    if woken { to_wake.push(waker.pid.clone()); }
                    !woken
                });
                for id in to_wake {
                    if let Some(mut proc) = self.sleeping.remove(&id) {
                        // past its time limit, it fails as it wakes (a late wake, Ex. a coarse timer, doesn't let it finish)
                        if Self::overdue(&proc) {
                            proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                        }
                        self.running.push(proc);
                    }
                }
            }

            // any limit < 1 will progress the process as much as possible per process
            // kept at 0 for now, but might change with future optimization or priority scheduling
            let limit: i32 = 0;
            let yield_enabled = !self.sleeping.is_empty() || self.running.len() > 1;
            /* let mut limit: i32 = 100;
            if !self.sleeping.is_empty() || self.running.len() > 1 {
                let len = (self.sleeping.len() + self.running.len()) as i32;
                limit = i32::max(10, 500 / len);
            } */

            for proc in self.running.iter_mut() {

                #[cfg(feature = "tokio")]
                {
                    // make sure each process has a handle to the correct runtime if needed
                    if self.tokio_runtime.is_some() {
                        proc.env.tokio_runtime = self.tokio_runtime.clone();
                    } else {
                        proc.env.tokio_runtime = None;
                    }
                }

                proc.env.yield_enabled = yield_enabled;
                proc.env.yield_by = self.slice.map(|slice| web_time::Instant::now() + slice);
                match proc.progress(graph, limit) {
                    Ok(state) => {
                        match state {
                            ProcRes::Exit(pid) => {
                                if let Some(pid) = pid {
                                    to_exit.push(pid);
                                } else {
                                    to_exit.push(proc.env.pid.clone());
                                }
                            },
                            ProcRes::Wait(pid) => {
                                proc.waiting = Some(pid);
                                to_wait.push(proc.env.pid.clone());
                            },
                            ProcRes::Sleep(wref) => {
                                to_sleep.push((proc.env.pid.clone(), proc.waker_ref(wref)));
                            },
                            ProcRes::SleepFor(dur) => {
                                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                                to_sleep.push((proc.env.pid.clone(), proc.waker_time(now + dur)));
                            },
                            ProcRes::Trace(n) => {
                                let trace = proc.trace(&graph, n);
                                if !graph.quiet { println!("{trace}"); }
                            },
                            ProcRes::Peek(n) => {
                                let trace = proc.peek(&graph, n);
                                if !graph.quiet { println!("{trace}"); }
                            },
                            ProcRes::More => {
                                if let Some(spawn) = proc.env.spawn.take() {
                                    // this is only set via the Spawn instruction, which creates a new PID each time
                                    // therefore, don't have to worry about collisions here
                                    to_spawn.push(spawn);
                                }
                            },
                            ProcRes::Done => {
                                if let Some(var) = proc.env.stack.pop() {
                                    proc.result = Some(var);
                                }
                                to_done.push(proc.env.pid.clone());
                            },
                        }
                    },
                    Err(error) => {
                        proc.error = Some(error);
                        to_err.push(proc.env.pid.clone());
                    }
                }
            }

            if !to_done.is_empty() {
                for id in to_done.drain(..) {
                    self.move_running_to_done(&graph, &id);
                }
            }

            if !to_wait.is_empty() {
                for id in to_wait.drain(..) {
                    self.move_running_to_waiting(&id);
                }
            }

            if !to_err.is_empty() {
                for id in to_err.drain(..) {
                    self.move_running_to_error(&graph, &id);
                }
            }

            if !to_spawn.is_empty() {
                for proc in to_spawn.drain(..) {
                    self.push_running_proc(*proc, graph);
                }
            }

            if !to_sleep.is_empty() {
                for (id, waker) in to_sleep.drain(..) {
                    self.move_running_to_sleeping(&id);
                    self.wakers.push(waker);
                }
            }

            let lost = self.lost_waits();
            for (id, waiting_proc) in &mut self.waiting {
                if let Some(wait_id) = &waiting_proc.waiting {
                    if lost.contains(id) {
                        // it would wait forever: fail the await instead, so the process can handle it
                        waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::PromiseLost)))]);
                        to_run.push(id.clone());
                    } else if let Some(done_proc) = self.done.remove(wait_id) {
                        // If the completed process has a result, push that to the waiting processes stack
                        if let Some(res) = done_proc.result {
                            waiting_proc.env.stack.push(res);
                        }
                        to_run.push(id.clone());
                    } else if let Some(error_proc) = self.errored.remove(wait_id) {
                        // Propagate the error back to the awaiting process, so that it can optionally handle it itself.
                        // Nothing is printed here: a caught error is handled, and one nobody catches is reported with
                        // where it started (its frames go along).
                        let frames = error_proc.error_frames(&graph).iter().map(|frame| format!("{}{}", frame.path, frame.place())).collect();
                        if let Some(error) = error_proc.error {
                            waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::AwaitError(Box::new(error), frames))))]);
                        }
                        to_run.push(id.clone());
                    } else if let Some(max) = &waiting_proc.env.max_execution_time {
                        if let Some(start) = &waiting_proc.env.start_time {
                            if &start.elapsed() > max {
                                // If the waiting process has outlived its ttl, then error
                                waiting_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                                to_run.push(id.clone());
                            }
                        }
                    }
                }
            }

            for (id, sleeping_proc) in &mut self.sleeping {
                if let Some(max) = &sleeping_proc.env.max_execution_time {
                    if let Some(start) = &sleeping_proc.env.start_time {
                        if &start.elapsed() > max {
                            // If the sleeping process has outlived its ttl, then error
                            sleeping_proc.instructions.push_next(vec![Arc::new(Base::CtrlAwaitError(Box::new(Error::ExecutionTimeout)))]);
                            to_run.push(id.clone());
                        }
                    }
                }
            }

            if !to_run.is_empty() {
                for id in to_run.drain(..) {
                    if let Some(mut proc) = self.waiting.remove(&id) {
                        proc.waiting = None;
                        self.running.push(proc);
                    } else if let Some(mut proc) = self.sleeping.remove(&id) {
                        proc.waiting = None;
                        self.running.push(proc);
                    }
                }
            }

            if !to_exit.is_empty() {
                for id in to_exit.drain(..) {
                    if let Some(proc) = self.waiting.remove(&id) {
                        if let Some(cb) = &mut self.done_callback {
                            if cb(graph, &proc) {
                                self.done.insert(id, proc);
                            } else {
                                self.errored.insert(id, proc);
                            }
                        } else {
                            self.done.insert(id, proc);
                        }
                    } else if let Some(proc) = self.sleeping.remove(&id) {
                        if let Some(cb) = &mut self.done_callback {
                            if cb(graph, &proc) {
                                self.done.insert(id, proc);
                            } else {
                                self.errored.insert(id, proc);
                            }
                        } else {
                            self.done.insert(id, proc);
                        }
                    } else {
                        self.move_running_to_done(graph, &id);
                    }
                }
            }
        }

        !self.running.is_empty() || !self.sleeping.is_empty()
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Single step async.
    pub async fn async_single_step(&mut self, graph: &mut Graph, yield_to_outer: bool) -> bool {
        let res = self.run_single_step(graph);
        #[cfg(not(feature = "js"))]
        let _ = yield_to_outer; // only used to yield to the JS event loop

        #[cfg(feature = "js")]
        if yield_to_outer {
            yield_to_event_loop().await;
        }
        res
    }

    #[cfg(any(feature = "js", feature = "py"))]
    /// End every unfinished process with this error (Ex. the host's call gate failed), so each call returns it.
    fn fail_all(&mut self, error: Error) {
        let mut unfinished: Vec<Process> = self.running.drain(..).collect();
        unfinished.extend(self.waiting.drain().map(|(_, proc)| proc));
        unfinished.extend(self.sleeping.drain().map(|(_, proc)| proc));
        for mut proc in unfinished {
            proc.error = Some(error.clone());
            self.errored.insert(proc.env.pid.clone(), proc);
        }
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Run functions with the given attributes in this graph.
    pub async fn async_run_attribute_functions(graph: &mut Graph, context: Option<String>, attributes: &Option<FxHashSet<String>>, throw: bool) -> Result<String, String> {
        Self::async_run_functions(graph, context, Func::all_functions(graph, attributes), throw).await
    }

    #[cfg(any(feature = "js", feature = "py"))]
    /// A process for each function (only those under the context path, when given).
    fn push_function_procs(&mut self, graph: &mut Graph, context: &Option<String>, functions: Vec<DataRef>) {
        for func_ref in functions {
            if let Some(context) = &context {
                for node in func_ref.data_nodes(graph) {
                    if let Some(node_path) = node.node_path(graph, true) {
                        let path = node_path.join(".");
                        if path.contains(context) {
                            let instruction = Arc::new(FuncCall {
                                as_ref: false,
                                cnull: false,
                                stack: false,
                                func: Some(func_ref.into()),
                                search: None,
                                args: Default::default(),
                                oself: None,
                                site: Default::default(),
                            }) as Arc<dyn Instruction>;
                            let proc = Process::from(instruction);
                            self.push_running_proc(proc, graph);
                            break;
                        }
                    }
                }
            } else {
                let instruction = Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    stack: false,
                    func: Some(func_ref.into()),
                    search: None,
                    args: Default::default(),
                    oself: None,
                    site: Default::default(),
                }) as Arc<dyn Instruction>;
                let proc = Process::from(instruction);
                self.push_running_proc(proc, graph);
            }
        }
    }

    #[cfg(any(feature = "js", feature = "py"))]
    /// What #[main] (or other attribute) functions returned or failed with, after they've run.
    fn run_report(&self, graph: &Graph, throw: bool) -> Result<String, String> {
        let mut output = String::from("");
        for (_, success) in &self.done {
            if success.env.call_stack.len() < 1 && success.instructions.entry.is_some() {
                let func = success.instructions.entry.clone().unwrap(); // is_some above
                if let Some(func) = func.as_dyn_any().downcast_ref::<Base>() {
                    match func {
                        Base::Literal(val) => {
                            if let Some(func_ref) = val.try_func() {
                                if let Some(name) = func_ref.data_name(graph) {
                                    let mut func_path = String::from("<unknown>");
                                    for node in func_ref.data_nodes(graph) {
                                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                    }
                                    // Only print something if there's a result
                                    if let Some(res) = &success.result {
                                        let suc_str = res.read().print(graph);
                                        let msg = format!("{} {} {} {} {}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), suc_str.bold().bright_cyan());
                                        if output.len() < 1 { output.push('\n'); }
                                        output.push_str(&msg);
                                    }
                                }
                            }
                        },
                        _ => {}
                    }
                }
            }
        }
        for (_, errored) in &self.errored {
            if errored.env.call_stack.len() > 0 {
                let func_ref = errored.env.call_stack.first().unwrap();
                if let Some(name) = func_ref.data_name(graph) {
                    let mut func_path = String::from("<unknown>");
                    for node in func_ref.data_nodes(graph) {
                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                    }
                    let err_str = errored.error_report(graph);
                    let msg = format!("{} {} {} {} {}\n{}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red(), err_str);
                    output.push_str(&msg);
                }
            }
        }

        if throw && self.errored.len() > 0 {
            Err(output)
        } else {
            Ok(output)
        }
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Run all given functions.
    pub async fn async_run_functions(graph: &mut Graph, context: Option<String>, functions: Vec<DataRef>, throw: bool) -> Result<String, String> {
        let mut rt = Self::default();
        for func_ref in functions {
            if let Some(context) = &context {
                for node in func_ref.data_nodes(&graph) {
                    if let Some(node_path) = node.node_path(&graph, true) {
                        let path = node_path.join(".");
                        if path.contains(context) {
                            let instruction = Arc::new(FuncCall {
                                as_ref: false,
                                cnull: false,
                                stack: false,
                                func: Some(func_ref.into()),
                                search: None,
                                args: Default::default(),
                                oself: None,
                                site: Default::default(),
                            }) as Arc<dyn Instruction>;
                            let proc = Process::from(instruction);
                            rt.push_running_proc(proc, graph);
                            break;
                        }
                    }
                }
            } else {
                let instruction = Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    stack: false,
                    func: Some(func_ref.into()),
                    search: None,
                    args: Default::default(),
                    oself: None,
                    site: Default::default(),
                }) as Arc<dyn Instruction>;
                let proc = Process::from(instruction);
                rt.push_running_proc(proc, graph);
            }
        }

        const YIELD_INTERVAL_MS: u64 = 20;
        let mut yield_to_outer = false;
        let mut last_yield = web_time::Instant::now();
        while rt.async_single_step(graph, yield_to_outer).await {
            yield_to_outer = false;
            if last_yield.elapsed().as_millis() as u64 >= YIELD_INTERVAL_MS {
                yield_to_outer = true;
                last_yield = web_time::Instant::now();
            }
        }

        let mut output = String::from("");
        for (_, success) in &rt.done {
            if success.env.call_stack.len() < 1 && success.instructions.entry.is_some() {
                let func = success.instructions.entry.clone().unwrap(); // is_some above
                if let Some(func) = func.as_dyn_any().downcast_ref::<Base>() {
                    match func {
                        Base::Literal(val) => {
                            if let Some(func_ref) = val.try_func() {
                                if let Some(name) = func_ref.data_name(graph) {
                                    let mut func_path = String::from("<unknown>");
                                    for node in func_ref.data_nodes(graph) {
                                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                    }
                                    // Only print something if there's a result
                                    if let Some(res) = &success.result {
                                        let suc_str = res.read().print(&graph);
                                        let msg = format!("{} {} {} {} {}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), suc_str.bold().bright_cyan());
                                        if output.len() < 1 { output.push('\n'); }
                                        output.push_str(&msg);
                                    }
                                }
                            }
                        },
                        _ => {}
                    }
                }
            }
        }
        for (_, errored) in &rt.errored {
            if errored.env.call_stack.len() > 0 {
                let func_ref = errored.env.call_stack.first().unwrap();
                if let Some(name) = func_ref.data_name(graph) {
                    let mut func_path = String::from("<unknown>");
                    for node in func_ref.data_nodes(graph) {
                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                    }
                    let err_str = errored.error_report(graph);
                    let msg = format!("{} {} {} {} {}\n{}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red(), err_str);
                    output.push_str(&msg);
                }
            }
        }

        if throw && rt.errored.len() > 0 {
            Err(output)
        } else {
            Ok(output)
        }
    }


    /*****************************************************************************
     * Run.
     *****************************************************************************/
    
    /// Run every `#[main]` function within this graph.
    /// If throw is false, this will only return Ok.
    pub fn run(graph: &mut Graph, context: Option<String>, throw: bool) -> Result<String, String> {
        Self::run_functions(graph, context, Func::main_functions(graph), throw)
    }

    /// Run functions with the given attributes in this graph.
    pub fn run_attribute_functions(graph: &mut Graph, context: Option<String>, attributes: &Option<FxHashSet<String>>, throw: bool) -> Result<String, String> {
        Self::run_functions(graph, context, Func::all_functions(graph, attributes), throw)
    }

    /// Run all given functions.
    pub fn run_functions(graph: &mut Graph, context: Option<String>, functions: Vec<DataRef>, throw: bool) -> Result<String, String> {
        let mut rt = Self::default();
        // the function each process starts with (errors before the call starts have no call stack)
        let mut entry_funcs: FxHashMap<SId, DataRef> = FxHashMap::default();
        for func_ref in functions {
            if let Some(context) = &context {
                for node in func_ref.data_nodes(&graph) {
                    if let Some(node_path) = node.node_path(&graph, true) {
                        let path = node_path.join(".");
                        if path.contains(context) {
                            let instruction = Arc::new(FuncCall {
                                as_ref: false,
                                cnull: false,
                                stack: false,
                                func: Some(func_ref.clone().into()),
                                search: None,
                                args: Default::default(),
                                oself: None,
                                site: Default::default(),
                            }) as Arc<dyn Instruction>;
                            let proc = Process::from(instruction);
                            let pid = rt.push_running_proc(proc, graph);
                entry_funcs.insert(pid, func_ref.clone());
                            break;
                        }
                    }
                }
            } else {
                let instruction = Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    stack: false,
                    func: Some(func_ref.clone().into()),
                    search: None,
                    args: Default::default(),
                    oself: None,
                    site: Default::default(),
                }) as Arc<dyn Instruction>;
                let proc = Process::from(instruction);
                let pid = rt.push_running_proc(proc, graph);
                entry_funcs.insert(pid, func_ref.clone());
            }
        }

        rt.run_to_complete(graph);
        let mut output = String::from("");
        for (_, success) in &rt.done {
            if success.env.call_stack.len() < 1 && success.instructions.entry.is_some() {
                let func = success.instructions.entry.clone().unwrap(); // is_some above
                if let Some(func) = func.as_dyn_any().downcast_ref::<Base>() {
                    match func {
                        Base::Literal(val) => {
                            if let Some(func_ref) = val.try_func() {
                                if let Some(name) = func_ref.data_name(graph) {
                                    let mut func_path = String::from("<unknown>");
                                    for node in func_ref.data_nodes(graph) {
                                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                    }
                                    // Only print something if there's a result
                                    if let Some(res) = &success.result {
                                        let suc_str = res.read().print(&graph);
                                        let msg = format!("{} {} {} {} {}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), suc_str.bold().bright_cyan());
                                        if output.len() < 1 { output.push('\n'); }
                                        output.push_str(&msg);
                                    }
                                }
                            }
                        },
                        _ => {}
                    }
                }
            }
        }
        for (_, errored) in &rt.errored {
            let func_ref = errored.env.call_stack.first().cloned().or_else(|| entry_funcs.get(&errored.env.pid).cloned());
            if let Some(func_ref) = &func_ref {
                if let Some(name) = func_ref.data_name(graph) {
                    let mut func_path = String::from("<unknown>");
                    for node in func_ref.data_nodes(graph) {
                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                    }
                    let err_str = errored.error_report(graph);
                    let msg = format!("{} {} {} {} {}\n{}\n", "main".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red(), err_str);
                    output.push_str(&msg);
                }
            }
        }

        if throw && rt.errored.len() > 0 {
            Err(output)
        } else {
            Ok(output)
        }
    }


    /*****************************************************************************
     * Test.
     *****************************************************************************/
    
    /// Test every #[test] function within this graph.
    /// Will insert callbacks into this runtime for printing results.
    /// If throw is false, this will only return Ok.
    pub fn test(graph: &mut Graph, context: Option<String>, throw: bool) -> Result<String, String> {
        Self::test_with(graph, context, throw, false)
    }

    /// Test every #[test] function, one at a time, reporting objects each test leaves behind: objects it
    /// created that nothing references (no field, and not inside a field's list, map, set, or tuple).
    /// A test that leaks fails. See test().
    pub fn test_leaks(graph: &mut Graph, context: Option<String>, throw: bool) -> Result<String, String> {
        Self::test_with(graph, context, throw, true)
    }

    /// Objects created since `before` that nothing references: no field holds them (directly or inside a
    /// list, map, set, or tuple), and they aren't roots. Only the top of each leaked subtree is returned.
    fn leaked_objects(graph: &Graph, before: &FxHashSet<NodeRef>) -> Vec<NodeRef> {
        fn collect(val: &Val, out: &mut FxHashSet<NodeRef>) {
            match val {
                Val::Obj(nref) => { out.insert(nref.clone()); },
                Val::List(vals) | Val::Tup(vals) => for val in vals.iter() { collect(&val.read(), out); },
                Val::Set(vals) => for val in vals { collect(&val.read(), out); },
                Val::Map(map) => for (key, val) in map { collect(&key.read(), out); collect(&val.read(), out); },
                _ => {}
            }
        }
        let created: Vec<NodeRef> = graph.nodes.keys().filter(|nref| !before.contains(*nref) && !graph.roots.contains(*nref)).cloned().collect();
        if created.is_empty() { return created; }

        let mut referenced = FxHashSet::default();
        for dref in graph.data.keys() {
            if let Some(field) = graph.get_stof_data::<Field>(dref) {
                collect(&field.value.read(), &mut referenced);
            }
        }
        let leaked: FxHashSet<NodeRef> = created.into_iter().filter(|nref| !referenced.contains(nref)).collect();
        let mut tops: Vec<NodeRef> = leaked.iter()
            .filter(|nref| nref.node_parent(graph).map(|parent| !leaked.contains(&parent)).unwrap_or(true))
            .cloned()
            .collect();
        tops.sort();
        tops
    }

    fn test_with(graph: &mut Graph, context: Option<String>, throw: bool, leaks: bool) -> Result<String, String> {
        // Create a fresh runtime
        let mut rt = Self::default();
        // the function each test's process starts with (errors before the call starts have no call stack). Shared
        // with the callbacks below: only these processes are tests. A process a test starts (Ex. an async block
        // that throws, for the test to catch) isn't, so its ending says nothing about the test.
        let entry_funcs: Arc<std::sync::Mutex<FxHashMap<SId, DataRef>>> = Default::default(); // shared with the (Send) callbacks
        // leak mode: processes are pushed and run one at a time below
        let mut queued: Vec<(Process, DataRef)> = Vec::new();

        // Load all processes for all test functions
        let mut count: usize = 0;
        for func_ref in Func::test_functions(&graph) {
            if let Some(context) = &context {
                for node in func_ref.data_nodes(&graph) {
                    if let Some(node_path) = node.node_path(&graph, true) {
                        let path = node_path.join(".");
                        if path.contains(context) {
                            let instruction = Arc::new(FuncCall {
                                as_ref: false,
                                cnull: false,
                                stack: false,
                                func: Some(func_ref.clone().into()),
                                search: None,
                                args: Default::default(),
                                oself: None,
                                site: Default::default(),
                            }) as Arc<dyn Instruction>;
                            let proc = Process::from(instruction);
                            count += 1;
                            if leaks {
                                queued.push((proc, func_ref.clone()));
                            } else {
                                let pid = rt.push_running_proc(proc, graph);
                                entry_funcs.lock().unwrap().insert(pid, func_ref.clone());
                            }
                            break;
                        }
                    }
                }
            } else {
                let instruction = Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    stack: false,
                    func: Some(func_ref.clone().into()),
                    search: None,
                    args: Default::default(),
                    oself: None,
                    site: Default::default(),
                }) as Arc<dyn Instruction>;
                let proc = Process::from(instruction);
                count += 1;
                if leaks {
                    queued.push((proc, func_ref.clone()));
                } else {
                    let pid = rt.push_running_proc(proc, graph);
                    entry_funcs.lock().unwrap().insert(pid, func_ref.clone());
                }
            }
        }

        // Create and set callbacks for printing successes and failures
        let callback_entries = entry_funcs.clone();
        rt.done_callback = Some(Box::new(move |graph, success| {
            // if this is a test and executed something, print out a success message
            if callback_entries.lock().unwrap().contains_key(&success.env.pid) && success.env.call_stack.len() < 1 && success.instructions.entry.is_some() {
                let func = success.instructions.entry.clone().unwrap(); // is_some above
                if let Some(func) = func.as_dyn_any().downcast_ref::<Base>() {
                    match func {
                        Base::Literal(val) => {
                            if let Some(func_ref) = val.try_func() {
                                if let Some(name) = func_ref.data_name(graph) {
                                    if let Some(func) = graph.get_stof_data::<Func>(&func_ref) {
                                        if func.attributes.contains_key("errors") {
                                            if !func.attributes.contains_key("silent") {
                                                let mut func_path = String::from("<unknown>");
                                                for node in func_ref.data_nodes(graph) {
                                                    func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                                }
                                                if !graph.quiet { println!("{} {} {} {} {}", "test".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red()); }
                                            }
                                            return false; // push to error instead of done
                                        } else if !func.attributes.contains_key("silent") {
                                            let mut func_path = String::from("<unknown>");
                                            for node in func_ref.data_nodes(graph) {
                                                func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                            }
                                            if !graph.quiet { println!("{} {} {} {} {}", "test".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "ok".bold().green()); }
                                        }
                                    }
                                }
                            }
                        },
                        _ => {}
                    }
                }
            }
            true
        }));
        let callback_entries = entry_funcs.clone();
        rt.err_callback = Some(Box::new(move |graph, errored| {
            // if this is a test, print out an error message
            let Some(entry) = callback_entries.lock().unwrap().get(&errored.env.pid).cloned() else { return true };
            let func_ref = errored.env.call_stack.first().cloned().or(Some(entry));
            if let Some(func_ref) = &func_ref {
                if let Some(name) = func_ref.data_name(graph) {
                    if let Some(func) = graph.get_stof_data::<Func>(&func_ref) {
                        if func.attributes.contains_key("errors") {
                            if !func.attributes.contains_key("silent") {
                                let mut func_path = String::from("<unknown>");
                                for node in func_ref.data_nodes(graph) {
                                    func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                                }
                                if !graph.quiet { println!("{} {} {} {} {}", "test".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "ok".bold().green()); }
                            }
                            return false; // push to done instead of to errored
                        } else if !func.attributes.contains_key("silent") {
                            let mut func_path = String::from("<unknown>");
                            for node in func_ref.data_nodes(graph) {
                                func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                            }
                            if !graph.quiet { println!("{} {} {} {} {}", "test".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red()); }
                        }
                    }
                }
            }
            true
        }));

        // Run to completion
        if !graph.quiet { println!("{} {} {} {}", "running".bold(), count, "tests".bold(), "...".dimmed()); }
        let start = SystemTime::now();
        // (test function, leaked objects): only filled in leak mode
        let mut leaked: Vec<(DataRef, Vec<NodeRef>)> = Vec::new();
        if leaks {
            for (proc, func_ref) in queued {
                let before: FxHashSet<NodeRef> = graph.nodes.keys().cloned().collect();
                let pid = rt.push_running_proc(proc, graph);
                entry_funcs.lock().unwrap().insert(pid, func_ref.clone());
                rt.run_to_complete(graph);
                let objects = Self::leaked_objects(graph, &before);
                if !objects.is_empty() { leaked.push((func_ref, objects)); }
            }
        } else {
            rt.run_to_complete(graph);
        }
        let duration = start.elapsed().unwrap_or_default();

        // Gather results and output
        let mut output = "\n".to_string();
        let mut result = "ok".bold().green();
        if rt.errored.len() > 0 {
            result = "failed".bold().red();
            output.push_str(&format!("{} failures:\n", rt.errored.len()));
            for (_, failure) in &rt.errored {
                let func_ref;
                let mut err_str = String::default();
                if failure.env.call_stack.len() > 0 {
                    func_ref = failure.env.call_stack.first().unwrap().clone();
                    if let Some(_err) = &failure.error {
                        err_str = failure.error_report(graph);
                    }
                } else if failure.error.is_some() && entry_funcs.lock().unwrap().contains_key(&failure.env.pid) {
                    // failed before the call started (Ex. a missing required argument)
                    func_ref = entry_funcs.lock().unwrap()[&failure.env.pid].clone();
                    err_str = failure.error_report(graph);
                } else if failure.env.call_stack.len() < 1 && failure.instructions.entry.is_some() {
                    let func = failure.instructions.entry.clone().unwrap(); // is_some above
                    if let Some(func) = func.as_dyn_any().downcast_ref::<Base>() {
                        match func {
                            Base::Literal(val) => {
                                if let Some(fref) = val.try_func() {
                                    func_ref = fref.dref;
                                    err_str = format!("\texpected to error, but received a result of '{:?}'", failure.result);
                                } else {
                                    continue;
                                }
                            },
                            _ => {
                                continue;
                            },
                        }
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }

                if let Some(name) = func_ref.data_name(graph) {
                    let mut func_path = String::from("<unknown>");
                    for node in func_ref.data_nodes(graph) {
                        func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                    }
                    output.push_str(&format!("\n{}: {}{}{} ...\n{}\n", "failed".bold().red(), func_path.italic().purple(), " @ ".dimmed(), name.as_ref().italic().blue(), err_str));
                }
            }
            output.push('\n');
        }
        // Leaks (leak mode): a leaking test fails, unless it already failed
        let errored_funcs: FxHashSet<DataRef> = rt.errored.iter()
            .filter_map(|(pid, failure)| failure.env.call_stack.first().cloned().or_else(|| entry_funcs.lock().unwrap().get(pid).cloned()))
            .collect();
        let mut leak_failures = 0;
        if !leaked.is_empty() {
            result = "failed".bold().red();
            output.push_str(&format!("{} leaking tests:\n", leaked.len()));
            for (func_ref, objects) in &leaked {
                if !errored_funcs.contains(func_ref) { leak_failures += 1; }
                let name = func_ref.data_name(graph).map(|name| name.to_string()).unwrap_or_default();
                let mut func_path = String::from("<unknown>");
                for node in func_ref.data_nodes(graph) {
                    func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                }
                output.push_str(&format!("\n{}: {}{}{} ... {} object{} never dropped\n", "leaked".bold().red(), func_path.italic().purple(), " @ ".dimmed(),
                    name.italic().blue(), objects.len(), if objects.len() == 1 { "" } else { "s" }));
                // where they are (by parent), most common first
                let mut parents: FxHashMap<String, usize> = FxHashMap::default();
                for object in objects {
                    let parent = object.node_parent(graph).and_then(|parent| parent.node_path(graph, true)).map(|path| path.join(".")).unwrap_or_else(|| "<root>".to_string());
                    *parents.entry(parent).or_default() += 1;
                }
                let mut parents: Vec<_> = parents.into_iter().collect();
                parents.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                for (parent, n) in parents.iter().take(5) {
                    output.push_str(&format!("  {n} on {parent} (drop it, or declare it with `using`)\n"));
                }
            }
            output.push('\n');
        }

        // a test whose process never finished (Ex. it waits on something that can't happen) didn't pass
        let entry_funcs = entry_funcs.lock().unwrap();
        let mut unfinished: Vec<&DataRef> = entry_funcs.iter()
            .filter(|(pid, _)| !rt.done.contains_key(*pid) && !rt.errored.contains_key(*pid))
            .map(|(_, func_ref)| func_ref)
            .collect();
        unfinished.sort();
        if !unfinished.is_empty() {
            result = "failed".bold().red();
            output.push_str(&format!("{} unfinished tests:\n", unfinished.len()));
            for func_ref in &unfinished {
                let name = func_ref.data_name(graph).map(|name| name.to_string()).unwrap_or_default();
                let mut func_path = String::from("<unknown>");
                for node in func_ref.data_nodes(graph) {
                    func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default();
                }
                output.push_str(&format!("\n{}: {}{}{} ... never finished (it waits on something that can't happen)\n", "unfinished".bold().red(), func_path.italic().purple(), " @ ".dimmed(), name.italic().blue()));
            }
            output.push('\n');
        }

        let failed = rt.errored.len() + leak_failures + unfinished.len();
        let passed = count.saturating_sub(failed);
        let dur = (duration.as_secs_f32() * 100.0).round() / 100.0;
        output.push_str(&format!("\ntest result: {}. {} passed; {} failed; finished in {}s\n", result, passed, failed, dur));

        if throw && failed > 0 {
            Err(output)
        } else {
            Ok(output)
        }
    }


    /*****************************************************************************
     * Static functions.
     *****************************************************************************/
    
    /// Call a singular function with this runtime.
    /// The search path is a host path (see `Graph::host_path`): relative to the main root when it names something there.
    pub fn call(graph: &mut Graph, search: &str, args: Vec<Val>) -> Result<Val, Error> {
        Self::call_stoppable(graph, search, args, None)
    }

    /// `call` that `stop` can end from outside, from any thread (Ex. a user presses Stop): its result is void then.
    /// ```ignore
    /// let stop = CallToken::default();
    /// let handle = stop.clone(); // stop.stop() from anywhere
    /// let result = Runtime::call_stoppable(&mut graph, "agent.run", vec![], Some(stop));
    /// ```
    pub fn call_stoppable(graph: &mut Graph, search: &str, args: Vec<Val>, stop: Option<CallToken>) -> Result<Val, Error> {
        let search = &graph.host_path(search, None);
        let mut arguments: Vector<Arc<dyn Instruction>> = Vector::default();
        for arg in args { arguments.push_back(Arc::new(Base::Literal(arg))); }
        let instruction = Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: None,
            search: Some(search.into()),
            args: arguments,
            oself: None,
            site: Default::default(),
        });
        Self::eval_stoppable(graph, instruction, stop)
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Call a singular function with this runtime.
    pub async fn async_call(graph: &mut Graph, search: &str, args: Vec<Val>) -> Result<Val, Error> {
        let search = &graph.host_path(search, None);
        let mut arguments: Vector<Arc<dyn Instruction>> = Vector::default();
        for arg in args { arguments.push_back(Arc::new(Base::Literal(arg))); }
        let instruction = Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: None,
            search: Some(search.into()),
            args: arguments,
            oself: None,
            site: Default::default(),
        });
        Self::async_eval(graph, instruction).await
    }
    
    /// Call a singular function with this runtime.
    pub fn call_func(graph: &mut Graph, func: &DataRef, args: Vec<Val>) -> Result<Val, Error> {
        if !func.type_of::<Func>(&graph) {
            return Err(Error::FuncDne(format!("Data Ptr not Func")));
        }
        let mut arguments: Vector<Arc<dyn Instruction>> = Vector::default();
        for arg in args { arguments.push_back(Arc::new(Base::Literal(arg))); }
        let instruction = Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: Some(func.clone().into()),
            search: None,
            args: arguments,
            oself: None,
            site: Default::default(),
        });
        Self::eval(graph, instruction)
    }
    
    /*****************************************************************************
     * Calling source without adding it to the document.
     *****************************************************************************/

    /// Call a function from Stof source without adding it to the document (Ex. a one-off script or check).
    /// The source's first function is called as if it were defined on the context object (the main root by
    /// default): self is the context, and the source's functions can call each other through self. Nothing
    /// the source declares stays in the document after the call (its fields are never added), so return
    /// values rather than objects declared in the source.
    pub fn call_source(graph: &mut Graph, src: &str, context: Option<NodeRef>, args: Vec<Val>) -> Result<Val, Error> {
        Self::call_source_stoppable(graph, src, context, args, None)
    }

    /// `call_source` that `stop` can end from outside (its result is void then).
    pub fn call_source_stoppable(graph: &mut Graph, src: &str, context: Option<NodeRef>, args: Vec<Val>, stop: Option<CallToken>) -> Result<Val, Error> {
        let (source, instruction) = SourceCall::new(graph, src, context, args)?;
        let result = Self::eval_stoppable(graph, instruction, stop);
        source.finish(graph);
        result
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Call a function from Stof source without adding it to the document (async functions can be awaited).
    /// See `call_source`.
    pub async fn async_call_source(graph: &mut Graph, src: &str, context: Option<NodeRef>, args: Vec<Val>) -> Result<Val, Error> {
        let (source, instruction) = SourceCall::new(graph, src, context, args)?;
        let result = Self::async_eval(graph, instruction).await;
        source.finish(graph);
        result
    }

    /// Evaluate a single instruction.
    /// Error returned to a host, with the Stof call stack (when there is one).
    fn located(error: Error, stack: String) -> Error {
        if stack.is_empty() { return error; }
        match error {
            Error::Located(..) => error,
            error => Error::Located(Box::new(error), stack),
        }
    }

    /// Creates a new runtime and process just for this (lightweight).
    /// Use this while parsing if needed.
    pub fn eval(graph: &mut Graph, instruction: Arc<dyn Instruction>) -> Result<Val, Error> {
        Self::eval_stoppable(graph, instruction, None)
    }

    /// Evaluate a single instruction, stopped from outside by `stop` (its result is void then).
    pub fn eval_stoppable(graph: &mut Graph, instruction: Arc<dyn Instruction>, stop: Option<CallToken>) -> Result<Val, Error> {
        let mut runtime = Self::default();
        runtime.stop = stop;
        let proc = Process::from(instruction);
        let pid = proc.env.pid.clone();
        
        runtime.push_running_proc(proc, graph);
        runtime.run_to_complete(graph);
        runtime.release_streams(graph, &pid);

        if let Some(proc) = runtime.done.remove(&pid) {
            if let Some(res) = proc.result {
                Ok(res.get())
            } else {
                Ok(Val::Void)
            }
        } else if let Some(proc) = runtime.errored.remove(&pid) {
            if let Some(err) = &proc.error {
                Err(Self::located(err.clone(), proc.error_stack(graph)))
            } else {
                Err(Error::NotImplemented)
            }
        } else {
            Err(Error::NotImplemented)
        }
    }

    #[cfg(any(feature = "js", feature = "tokio"))]
    /// Evaluate a single instruction.
    /// Creates a new runtime and process just for this (lightweight).
    /// Use this while parsing if needed.
    pub async fn async_eval(graph: &mut Graph, instruction: Arc<dyn Instruction>) -> Result<Val, Error> {
        let mut runtime = Self::default();
        let proc = Process::from(instruction);
        let pid = proc.env.pid.clone();
        
        runtime.push_running_proc(proc, graph);
        
        const YIELD_INTERVAL_MS: u64 = 20;
        let mut yield_to_outer = false;
        let mut last_yield = web_time::Instant::now();
        while runtime.async_single_step(graph, yield_to_outer).await {
            yield_to_outer = false;
            if last_yield.elapsed().as_millis() as u64 >= YIELD_INTERVAL_MS {
                yield_to_outer = true;
                last_yield = web_time::Instant::now();
            }
        }
        runtime.release_streams(graph, &pid);

        if let Some(proc) = runtime.done.remove(&pid) {
            if let Some(res) = proc.result {
                Ok(res.get())
            } else {
                Ok(Val::Void)
            }
        } else if let Some(proc) = runtime.errored.remove(&pid) {
            if let Some(err) = &proc.error {
                Err(Self::located(err.clone(), proc.error_stack(graph)))
            } else {
                Err(Error::NotImplemented)
            }
        } else {
            Err(Error::NotImplemented)
        }
    }

    #[cfg(feature = "tokio")]
    /// Set tokio runtime handle for Stof.
    pub fn set_tokio_runtime(runtime: tokio::runtime::Handle) {
        let mut tokio_handle = TOKIO_HANDLE_OVERRIDE.write();
        *tokio_handle = Some(runtime);
    }
}

#[cfg(any(feature = "js", feature = "py"))]
/// A call that a host runs one step at a time, letting go of the document between steps (`StofDoc.call`,
/// `callSource`, and `run` in doc.ts; `Doc.call`, `call_source`, and `run` in Python).
///
/// In JavaScript, each step is a synchronous call into WebAssembly, so if the engine ever traps (Ex. runs out of
/// memory), the host's `try` catches it and the call fails, instead of the trap escaping from a promise callback that
/// nothing can catch (which ended the Node.js process). Between steps the host awaits its call gate, and every 20 ms
/// it yields to the event loop (setTimeout 0), so host promises and timers run. In Python, the document's lock is let
/// go while the call waits (Ex. on the network: `idle`), so other threads' calls run meanwhile.
pub struct HostTask {
    runtime: Runtime,
    kind: HostTaskKind,
    last_yield: web_time::Instant,
}
#[cfg(any(feature = "js", feature = "py"))]
enum HostTaskKind {
    /// One process, whose result is the call's result (and the source to remove after, for `callSource`).
    Eval(SId, Option<SourceCall>),
    /// Functions run by attribute (Ex. #[main]), reported together.
    Run(bool),
    Finished,
}
#[cfg(any(feature = "js", feature = "py"))]
impl HostTask {
    /// How often a step asks the host to yield to the event loop.
    const YIELD_INTERVAL: web_time::Duration = web_time::Duration::from_millis(20);

    fn eval(graph: &mut Graph, instruction: Arc<dyn Instruction>, source: Option<SourceCall>) -> Self {
        let mut runtime = Runtime::default();
        runtime.slice = Some(Self::YIELD_INTERVAL); // the event loop gets a turn, however busy a process is
        let proc = Process::from(instruction);
        let pid = proc.env.pid.clone();
        runtime.push_running_proc(proc, graph);
        Self { runtime, kind: HostTaskKind::Eval(pid, source), last_yield: web_time::Instant::now() }
    }

    /// Call a function by path.
    pub fn call(graph: &mut Graph, search: &str, args: Vec<Val>) -> Self {
        let search = graph.host_path(search, None);
        let mut arguments: Vector<Arc<dyn Instruction>> = Vector::default();
        for arg in args { arguments.push_back(Arc::new(Base::Literal(arg))); }
        let instruction = Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: None,
            search: Some(search.into()),
            args: arguments,
            oself: None,
            site: Default::default(),
        });
        Self::eval(graph, instruction, None)
    }

    /// Call the first function in some Stof source (see `Runtime::call_source`).
    pub fn call_source(graph: &mut Graph, src: &str, context: Option<NodeRef>, args: Vec<Val>) -> Result<Self, Error> {
        let (source, instruction) = SourceCall::new(graph, src, context, args)?;
        Ok(Self::eval(graph, instruction, Some(source)))
    }

    /// Run the functions with these attributes (#[main] by default).
    pub fn run(graph: &mut Graph, attributes: &Option<FxHashSet<String>>, throw: bool) -> Self {
        let mut runtime = Runtime::default();
        runtime.slice = Some(Self::YIELD_INTERVAL);
        let functions = Func::all_functions(graph, attributes);
        runtime.push_function_procs(graph, &None, functions);
        Self { runtime, kind: HostTaskKind::Run(throw), last_yield: web_time::Instant::now() }
    }

    /// Stop this call from outside with this token (`Stof::exit`).
    pub fn set_stop(&mut self, stop: CallToken) {
        self.runtime.set_stop(stop);
    }

    /// Run one step: 0 when the call is finished, 1 for more, 2 for more after yielding to the event loop.
    pub fn step(&mut self, graph: &mut Graph) -> u8 {
        if !self.runtime.run_single_step(graph) { return 0; }
        if self.last_yield.elapsed() >= Self::YIELD_INTERVAL {
            self.last_yield = web_time::Instant::now();
            return 2;
        }
        1
    }

    /// Whether the call is only waiting (its processes are asleep: Ex. on the network or a timer), so the host can let
    /// go of the document until one wakes.
    pub fn idle(&self) -> bool {
        self.runtime.running.is_empty() && !self.runtime.sleeping.is_empty()
    }

    /// What an idle call waits on (see `Waits`): the host sleeps until one of its wake references is set (its wake
    /// hook is told), its wake time comes, or the call is stopped, then steps it again.
    pub fn waits(&self) -> Waits {
        self.runtime.waits()
    }

    /// End the call with this error (Ex. the host's call gate failed).
    pub fn fail(&mut self, message: String) {
        self.runtime.fail_all(Error::Custom(message.into()));
    }

    /// The call's result (`call` and `call_source`), once `step` returns 0.
    pub fn result(&mut self, graph: &mut Graph) -> Result<Val, Error> {
        match std::mem::replace(&mut self.kind, HostTaskKind::Finished) {
            HostTaskKind::Eval(pid, source) => {
                self.runtime.release_streams(graph, &pid); // what it opened outlives it (see release_streams)
                let result = if let Some(proc) = self.runtime.done.remove(&pid) {
                    Ok(proc.result.map(|res| res.get()).unwrap_or(Val::Void))
                } else if let Some(proc) = self.runtime.errored.remove(&pid) {
                    match &proc.error {
                        Some(err) => Err(Runtime::located(err.clone(), proc.error_stack(graph))),
                        None => Err(Error::NotImplemented),
                    }
                } else {
                    Err(Error::NotImplemented)
                };
                if let Some(source) = source { source.finish(graph); }
                result
            },
            _ => Err(Error::Custom("this call has no single result (or it was already taken)".into())),
        }
    }

    /// The report of the functions run (`run`), once `step` returns 0.
    pub fn report(&mut self, graph: &Graph) -> Result<String, String> {
        match std::mem::replace(&mut self.kind, HostTaskKind::Finished) {
            HostTaskKind::Run(throw) => self.runtime.run_report(graph, throw),
            _ => Err("this call has no report (or it was already taken)".into()),
        }
    }
}

/// A function from source, set up to call without adding it to the document (see `Runtime::call_source`).
/// The source is parsed into a scratch root, and its functions are attached to the context object for the
/// call (so self is the context and they can call each other), then detached and removed by `finish`.
struct SourceCall {
    scratch: NodeRef,
    context: NodeRef,
    attached: Vec<DataRef>,
}
impl SourceCall {
    /// Parse the source and make the call to its first function.
    fn new(graph: &mut Graph, src: &str, context: Option<NodeRef>, args: Vec<Val>) -> Result<(Self, Arc<dyn Instruction>), Error> {
        let context = match context {
            Some(context) => context,
            None => graph.ensure_main_root(),
        };
        let scratch = graph.insert_root(format!("__source_{}", crate::model::random_string(10)));
        let mut source = Self { scratch: scratch.clone(), context: context.clone(), attached: Vec::new() };

        let mut profile = Profile::prod();
        profile.debug_info = true; // errors point at the line in the source (it isn't kept, so size doesn't matter)
        if let Err(error) = graph.string_import("stof", src, Some(scratch.clone()), &profile) {
            source.finish(graph);
            return Err(error);
        }

        // The source's functions, in order (the first is the one called)
        let mut funcs = Vec::new();
        if let Some(node) = scratch.node(graph) {
            for (name, dref) in &node.data {
                if dref.type_of::<Func>(graph) { funcs.push((name.clone(), dref.clone())); }
            }
        }
        let Some((_, func)) = funcs.first().cloned() else {
            source.finish(graph);
            return Err(Error::Custom("call source: the source has no function to call (Ex. 'fn check(x: int) -> bool { x > 0 }')".into()));
        };

        // Attach them to the context for the call, without replacing anything it already has
        if let Some(node) = context.node(graph) {
            if let Some((name, _)) = funcs.iter().find(|(name, _)| node.data.contains_key(name)) {
                let message = format!("call source: the source declares '{name}', which the object already has (rename it in the source)");
                source.finish(graph);
                return Err(Error::Custom(message.into()));
            }
        }
        graph.without_seals(|graph| { // the host's call, on a sealed object too (detached after)
            for (_, dref) in funcs {
                if graph.attach_data(&context, &dref) { source.attached.push(dref); }
            }
        });

        let mut arguments: Vector<Arc<dyn Instruction>> = Vector::default();
        for arg in args { arguments.push_back(Arc::new(Base::Literal(arg))); }
        let instruction = Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: Some(func.into()),
            search: None,
            args: arguments,
            oself: Some(Arc::new(Base::Literal(Val::Obj(context)))),
            site: Default::default(),
        });
        Ok((source, instruction))
    }

    /// Detach the source's functions from the context and remove everything the source declared.
    fn finish(self, graph: &mut Graph) {
        graph.without_seals(|graph| { // detach from a sealed context too (attached the same way)
            for dref in &self.attached {
                graph.remove_data(dref, Some(self.context.clone()));
            }
        });
        graph.remove_node(&self.scratch, true);
    }
}

#[cfg(feature = "js")]
/// Yield to the JS macrotask queue (setTimeout 0), so async host work (fetch, timers) can run.
/// Promise microtasks wouldn't let the event loop turn. Without a setTimeout, it doesn't yield.
async fn yield_to_event_loop() {
    use wasm_bindgen::JsCast;
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let global = js_sys::global();
        let set_timeout = js_sys::Reflect::get(&global, &"setTimeout".into()).ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        let scheduled = set_timeout.is_some_and(|set_timeout| {
            let args = js_sys::Array::new();
            args.push(&resolve);
            args.push(&0.into());
            set_timeout.apply(&global, &args).is_ok()
        });
        if !scheduled {
            let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}



#[cfg(test)]
mod stop_tests {
    use std::time::{Duration, Instant};
    use crate::{model::{Graph, Profile}, runtime::{CallToken, Runtime, Val}};

    /// Call `name` with a token that's stopped after `after` from another thread; give the result and how long it took.
    fn stopped_after(src: &str, name: &str, after: Duration) -> (Val, Duration) {
        let mut graph = Graph::default();
        graph.parse_stof_src(src, None, Profile::default()).unwrap();
        let stop = CallToken::default();
        let handle = stop.clone();
        std::thread::spawn(move || { std::thread::sleep(after); handle.stop(); });
        let start = Instant::now();
        let res = Runtime::call_stoppable(&mut graph, name, vec![], Some(stop)).unwrap();
        (res, start.elapsed())
    }

    #[test]
    fn stops_a_busy_loop() {
        let (res, took) = stopped_after("fn spin() { let i = 0; loop { i += 1; } }", "spin", Duration::from_millis(100));
        assert_eq!(res, Val::Void);
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn stops_a_sleeping_loop_and_its_children() {
        let (res, took) = stopped_after("fn naps() -> int { loop { sleep(5ms); } 1 }", "naps", Duration::from_millis(100));
        assert_eq!(res, Val::Void);
        assert!(took < Duration::from_secs(2), "{took:?}");

        let src = "fn parent() -> int { const child = async { loop { sleep(5ms); } }; const other = async { let i = 0; loop { i += 1; } }; await child; 2 }";
        let (res, took) = stopped_after(src, "parent", Duration::from_millis(100));
        assert_eq!(res, Val::Void);
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn stopped_before_and_never_stopped() {
        let mut graph = Graph::default();
        graph.parse_stof_src("fn add(a: int, b: int) -> int { a + b }", None, Profile::default()).unwrap();
        let stop = CallToken::default();
        assert_eq!(Runtime::call_stoppable(&mut graph, "add", vec![Val::from(1), Val::from(2)], Some(stop.clone())).unwrap(), Val::from(3));
        assert!(stop.stop());
        assert!(!stop.stop(), "already stopped");
        assert_eq!(Runtime::call_stoppable(&mut graph, "add", vec![Val::from(1), Val::from(2)], Some(stop)).unwrap(), Val::Void);
        assert_eq!(Runtime::call(&mut graph, "add", vec![Val::from(1), Val::from(2)]).unwrap(), Val::from(3));
    }

    /// Run `name` a step at a time on a runtime with this time slice, stopping it after `stop_at` steps if given: its
    /// result (None if stopped or failed), how many steps it took, and the longest one.
    fn sliced(src: &str, name: &str, slice: Duration, stop_at: Option<usize>) -> (Option<Val>, usize, Duration) {
        use std::sync::Arc;
        use crate::runtime::{instructions::call::FuncCall, proc::Process};
        let mut graph = Graph::default();
        graph.parse_stof_src(src, None, Profile::default()).unwrap();
        let mut runtime = Runtime::default();
        runtime.slice = Some(slice);
        let stop = CallToken::default();
        runtime.set_stop(stop.clone());
        let search = graph.host_path(name, None);
        let call = Arc::new(FuncCall { as_ref: false, cnull: false, stack: false, func: None, search: Some(search.into()), args: Default::default(), oself: None, site: Default::default() });
        let proc = Process::from(call as Arc<dyn crate::runtime::instruction::Instruction>);
        let pid = proc.env.pid.clone();
        runtime.push_running_proc(proc, &mut graph);
        let (mut steps, mut longest) = (0, Duration::ZERO);
        loop {
            if stop_at == Some(steps) { stop.stop(); }
            let start = Instant::now();
            let more = runtime.run_single_step(&mut graph);
            longest = longest.max(start.elapsed());
            if !more { break; }
            steps += 1;
            assert!(steps < 1_000_000, "never finished");
        }
        (runtime.done.remove(&pid).and_then(|proc| proc.result.map(|res| res.get())), steps, longest)
    }

    #[test]
    fn a_time_slice_hands_back_a_busy_process() {
        // a busy loop with calls, try/catch, a sort with a compare function (run in one go), and an async child: the
        // same result however many slices it takes
        let src = r#"
            fn cmp(a: int, b: int) -> int { b - a }
            fn add(a: int, b: int) -> int { a + b }
            fn work() -> int {
                const child = async { let n = 0; for (let i = 0; i < 20000; i++) n += 1; n };
                let total = 0;
                for (let i = 0; i < 60000; i++) {
                    total = self.add(total, i % 7);
                    if (i % 1000 == 0) { try { throw('x'); } catch { total += 1; } }
                    if (i % 20000 == 0) { const l = [3, 1, 2]; l.sort_by(self.cmp); total += l[0]; }
                }
                total + await child
            }
            fn spin() -> int { let i = 0; loop { i += 1; } i }
        "#;
        let expected = {
            let mut graph = Graph::default();
            graph.parse_stof_src(src, None, Profile::default()).unwrap();
            Runtime::call(&mut graph, "work", vec![]).unwrap()
        };
        let (res, steps, longest) = sliced(src, "work", Duration::from_micros(200), None);
        assert_eq!(res, Some(expected.clone()));
        assert!(steps > 10, "handed back {steps} times");
        assert!(longest < Duration::from_millis(500), "{longest:?}");
        let (res, _, _) = sliced(src, "work", Duration::from_secs(60), None);
        assert_eq!(res, Some(expected), "a long slice");

        // a busy loop that never ends hands back every slice, so the host can stop it between steps
        let (res, steps, longest) = sliced(src, "spin", Duration::from_millis(5), Some(20));
        assert_eq!(res, None, "stopped");
        assert_eq!(steps, 20);
        assert!(longest < Duration::from_millis(500), "{longest:?}");
    }

    #[test]
    /// A promise from an earlier call can't resolve in this one: awaiting it is an error, not a wait forever.
    fn a_promise_from_another_call() {
        let mut graph = Graph::default();
        graph.parse_stof_src("async fn later() -> int { 1 } fn keep() { self.kept = self.later(); } fn use_it() -> str { try { await self.kept; 'resolved' } catch (e) { e } }", None, Profile::default()).unwrap();
        graph.quiet = true;
        Runtime::call(&mut graph, "keep", vec![]).unwrap();
        assert_eq!(Runtime::call(&mut graph, "use_it", vec![]).unwrap(), Val::from("PromiseLost"));
    }

    #[test]
    /// A test that never finishes fails (before, it counted as passed): here two processes await each other.
    fn an_unfinished_test_fails() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            #[test] fn stuck() {
                self.a = async { sleep(1ms); return await self.b; };
                self.b = async { sleep(1ms); return await self.a; };
                await self.a;
            }
            #[test] fn fine() {}
        "#, None, Profile::test()).unwrap();
        graph.quiet = true;
        let report = Runtime::test(&mut graph, None, false).unwrap();
        assert!(report.contains("1 passed; 1 failed"), "{report}");
        assert!(report.contains("unfinished") && report.contains("stuck"), "{report}");
        assert!(Runtime::test(&mut graph, None, true).is_err(), "an error when it should throw");
    }

    #[test]
    /// A process a test starts isn't the test: one that throws for the test to catch didn't fail it (the runner printed
    /// "failed" for the test each time one did), and an #[errors] test that awaits one that throws did error (the runner
    /// took the thrown error as the test erroring as expected, kept it from the await, and then failed the test).
    fn processes_a_test_starts_arent_the_test() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            #[test] fn catches() {
                let caught = '';
                try { await async { throw('boom'); }; } catch (e: str) { caught = e; }
                assert_eq(caught, 'boom');
            }
            #[test]
            #[errors]
            fn errors_through_await() { await async { throw('boom'); }; }
        "#, None, Profile::test()).unwrap();
        graph.quiet = true;
        let report = Runtime::test(&mut graph, None, false).unwrap();
        assert!(report.contains("2 passed; 0 failed"), "{report}");
    }

    #[test]
    /// A caught error from an awaited process is handled, so nothing is printed (the runtime printed an "await error"
    /// report for each one before). One nobody catches is reported with the frames where it started.
    fn an_awaited_error_says_where_it_started() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            async fn inner() -> int { throw('boom'); }
            fn middle() -> int { await self.inner() }
            fn caught() -> str { try { await self.inner(); } catch (e) { return e; } 'none' }
            #[test] fn uncaught() { self.middle(); }
        "#, None, Profile::test()).unwrap();
        assert_eq!(Runtime::call(&mut graph, "caught", vec![]).unwrap(), Val::from("boom"));
        match Runtime::call(&mut graph, "middle", vec![]) {
            Err(error) => match error.inner() {
                crate::runtime::Error::AwaitError(inner, frames) => {
                    assert_eq!(inner.message(), "boom");
                    assert!(frames[0].starts_with("root.inner (2:"), "innermost first: {frames:?}");
                },
                other => panic!("{other:?}"),
            },
            Ok(value) => panic!("{value:?}"),
        }
        graph.quiet = true;
        let report = Runtime::test(&mut graph, None, false).unwrap();
        assert!(report.contains("in the awaited call:") && report.contains("root.inner"), "{report}");
    }

    #[test]
    /// Busy loops in processes running side by side (tests, or async blocks) still hit the time limit: with several
    /// running, a process's turn is shorter than the interval between clock reads.
    fn busy_loops_side_by_side_stop() {
        let mut graph = Graph::default();
        let src = r#"
            fn spin() { let i = 0; while (true) { i += 1; } }
            #[test] fn first() { self.spin(); }
            #[test] fn second() { self.spin(); }
            #[test] fn third() { self.spin(); }
            fn both() { const a = async self.spin(); const b = async self.spin(); await a; await b; }
        "#;
        graph.parse_stof_src(src, None, Profile::test()).unwrap();
        graph.quiet = true;
        graph.max_execution_time = Some(Duration::from_millis(100));

        let started = web_time::Instant::now();
        assert!(graph.test(None, true).is_err());
        assert!(Runtime::call(&mut graph, "both", vec![]).is_err());
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    /// A process that wakes past its time limit fails as it wakes: a host's timer can fire late (Ex. a busy machine),
    /// and the late wake doesn't let it finish.
    fn a_late_wake_past_the_time_limit_fails() {
        let mut graph = Graph::default();
        graph.parse_stof_src("fn nap() -> int { sleep(100ms); 1 }", None, Profile::default()).unwrap();
        graph.quiet = true;
        graph.max_execution_time = Some(Duration::from_millis(50));
        use std::sync::Arc;
        use crate::runtime::{Error, instruction::Instruction, instructions::call::FuncCall, proc::Process};
        let instruction: Arc<dyn Instruction> = Arc::new(FuncCall {
            as_ref: false, cnull: false, stack: false, func: None, search: Some(graph.host_path("nap", None).into()),
            args: Default::default(), oself: None, site: Default::default(),
        });
        let mut runtime = Runtime::default();
        let proc = Process::from(instruction);
        let pid = proc.env.pid.clone();
        runtime.push_running_proc(proc, &mut graph);
        while !runtime.running.is_empty() { runtime.run_single_step(&mut graph); } // asleep now
        assert!(!runtime.sleeping.is_empty());

        // the host steps it late: past its sleep (100 ms) and its limit (50 ms) both
        std::thread::sleep(Duration::from_millis(200));
        while runtime.run_single_step(&mut graph) {}
        assert!(runtime.done.get(&pid).is_none(), "it shouldn't finish");
        let failed = runtime.errored.get(&pid).expect("it fails");
        assert!(matches!(failed.error, Some(Error::ExecutionTimeout)), "{:?}", failed.error);
    }

    #[test]
    fn a_call_can_have_its_own_time_limit() {
        let mut graph = Graph::default();
        let src = "fn nap() -> int { sleep(150ms); 1 } fn child_nap() -> int { const c = async { sleep(150ms); 2 }; await c } fn add(a: int, b: int) -> int { a + b }";
        graph.parse_stof_src(src, None, Profile::default()).unwrap();
        graph.quiet = true;

        // the document's limit is too short for these calls
        graph.max_execution_time = Some(Duration::from_millis(50));
        assert!(Runtime::call(&mut graph, "nap", vec![]).is_err());
        assert!(Runtime::call_stoppable(&mut graph, "nap", vec![], Some(CallToken::default())).is_err(), "a plain token keeps the document's limit");

        // a longer limit, or none, for this call only; its async children have it too
        let longer = Some(CallToken::with_limit(Some(Duration::from_secs(10))));
        assert_eq!(Runtime::call_stoppable(&mut graph, "nap", vec![], longer.clone()).unwrap(), Val::from(1));
        assert_eq!(Runtime::call_stoppable(&mut graph, "child_nap", vec![], longer).unwrap(), Val::from(2));
        assert_eq!(Runtime::call_stoppable(&mut graph, "child_nap", vec![], Some(CallToken::with_limit(None))).unwrap(), Val::from(2));
        assert!(Runtime::call(&mut graph, "nap", vec![]).is_err(), "the document's limit is unchanged");

        // a shorter limit than the document's
        graph.max_execution_time = None;
        let shorter = Some(CallToken::with_limit(Some(Duration::from_millis(50))));
        assert!(Runtime::call_stoppable(&mut graph, "nap", vec![], shorter.clone()).is_err());
        assert!(Runtime::call_stoppable(&mut graph, "child_nap", vec![], shorter.clone()).is_err());
        assert_eq!(Runtime::call_stoppable(&mut graph, "add", vec![Val::from(1), Val::from(2)], shorter).unwrap(), Val::from(3));
        assert_eq!(Runtime::call(&mut graph, "nap", vec![]).unwrap(), Val::from(1));

        // a token with a limit still stops
        let token = CallToken::with_limit(None);
        token.stop();
        assert_eq!(Runtime::call_stoppable(&mut graph, "nap", vec![], Some(token)).unwrap(), Val::Void);
    }
}
