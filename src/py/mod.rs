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

pub mod value;
pub mod func;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use std::ops::{Deref, DerefMut};
use pyo3::{PyTraverseError, PyVisit, exceptions::{PyRuntimeError, PyValueError}, prelude::*, types::PyDict};
use rustc_hash::{FxHashMap, FxHashSet};
use crate::{model::{Graph, Profile}, py::{func::{Driving, PyFuncs, has_host_calls, run_host_calls, set_py_lib_func}, value::{py_any_to_val, val_to_py}}, runtime::{HostTask, CallToken, Val, Variable, instruction::Instruction, instructions::Base, proc::ProcEnv, set_wake_hook}};


#[pyclass(frozen)]
/// A Stof document. Safe to share across threads: a running call releases the GIL, so other Python threads go on, and
/// it lets go of the document while it waits (Ex. on the network or a timer), so calls from other threads run
/// meanwhile. Between waits a call has the document to itself.
pub struct Doc {
    inner: Mutex<DocInner>,
    /// The thread running a call on this document (0 when none): a call back into it from that thread (Ex. from a
    /// library function the call ran) is an error instead of a deadlock.
    owner: AtomicU64,
    /// How many threads are waiting for the document (see lock): a call letting go of it waits for one to take it, so
    /// the waiting threads get their turn instead of the call taking it straight back.
    waiting: AtomicU64,
    /// The calls running with an id (call(.., id=...)), so exit(id) can stop one from another thread. Outside the
    /// document's lock, which the running call holds.
    calls: Mutex<FxHashMap<String, CallToken>>,
    /// The AiHost library's state (ai_provider): its providers and the calls they're running. Made on first use.
    ai_host: Mutex<Option<Py<PyAny>>>,
    /// The Python library functions (lib, and AiHost's), which the document's library table only refers to weakly.
    /// Outside the document's lock, so the garbage collector can look at them while a call runs (see __traverse__).
    py_funcs: Mutex<PyFuncs>,
}

/// A call's id while it runs: removed when the call ends, however it ends.
struct CallEntry<'a> {
    calls: &'a Mutex<FxHashMap<String, CallToken>>,
    id: Option<String>,
}
impl Drop for CallEntry<'_> {
    fn drop(&mut self) {
        if let Some(id) = &self.id {
            if let Ok(mut calls) = self.calls.lock() { calls.remove(id); }
        }
    }
}


/// What the lock guards.
struct DocInner {
    graph: Graph,
}


impl Doc {
    /// A document for this graph.
    fn with_graph(graph: Graph) -> Self {
        set_wake_hook(Some(wake_waiters)); // a call that only waits sleeps until what it waits on is set (see drive)
        Self { inner: Mutex::new(DocInner { graph }), owner: AtomicU64::new(0), waiting: AtomicU64::new(0), calls: Default::default(), ai_host: Mutex::new(None), py_funcs: Default::default() }
    }
}


/// A call that only waits (see Doc::drive): set and notified when something it waits on is set, or it's stopped.
#[derive(Default)]
struct WaitSignal {
    woken: Mutex<bool>,
    ready: Condvar,
}
impl WaitSignal {
    fn wake(&self) {
        if let Ok(mut woken) = self.woken.lock() { *woken = true; }
        self.ready.notify_all();
    }
}

/// Every waiting call is also under this key (no wake reference has it), so a stop wakes calls that wait on a time.
const ANY: usize = 0;

/// The calls waiting on each wake reference (by `wake_id`), across documents and threads.
static WAITERS: Mutex<Option<FxHashMap<usize, Vec<Arc<WaitSignal>>>>> = Mutex::new(None);

/// The engine's wake hook: a wake reference was set (from any thread), so the calls waiting on it go on.
fn wake_waiters(id: usize) {
    let signals = match WAITERS.lock() {
        Ok(mut waiters) => waiters.as_mut().and_then(|waiters| waiters.remove(&id)),
        Err(_) => None,
    };
    for signal in signals.unwrap_or_default() { signal.wake(); }
}

/// Wake every waiting call (Ex. one was stopped: it checks at its next step).
fn wake_all_waiters() {
    let all: Vec<Arc<WaitSignal>> = match WAITERS.lock() {
        Ok(mut waiters) => waiters.as_mut().map(|waiters| waiters.drain().flat_map(|(_, signals)| signals).collect()).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    for signal in all { signal.wake(); }
}

/// The longest an idle call sleeps before it checks again, whatever it waits on: a safety net, never the usual way it
/// wakes (that's its wake hook, its wake time, or a stop).
const WAIT_BACKSTOP: Duration = Duration::from_secs(1);

/// Sleep until something `task` waits on is set (its wake hook), its soonest wake time comes, or it's stopped.
fn wait_for(task: &mut HostTask) {
    let waits = task.waits();
    if waits.ready { return; }
    let signal = Arc::new(WaitSignal::default());
    if let Ok(mut waiters) = WAITERS.lock() {
        let waiters = waiters.get_or_insert_with(FxHashMap::default);
        for id in waits.ids.iter().chain(std::iter::once(&ANY)) { waiters.entry(*id).or_default().push(signal.clone()); }
    }
    // set before it was registered (Ex. by a network thread just now): nothing would tell it, so go on now
    let ready = task.waits().ready;
    if !ready {
        let limit = waits.wake_in.map_or(WAIT_BACKSTOP, |wake_in| wake_in.min(WAIT_BACKSTOP));
        if let Ok(woken) = signal.woken.lock() {
            let _ = signal.ready.wait_timeout_while(woken, limit, |woken| !*woken);
        }
    }
    if let Ok(mut waiters) = WAITERS.lock() {
        if let Some(waiters) = waiters.as_mut() {
            for id in waits.ids.iter().chain(std::iter::once(&ANY)) {
                if let Some(signals) = waiters.get_mut(id) {
                    signals.retain(|other| !Arc::ptr_eq(other, &signal));
                    if signals.is_empty() { waiters.remove(id); }
                }
            }
        }
    }
}


/// A small ID for the current thread (std's ThreadId has no stable number).
fn thread_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local! { static NUMBER: u64 = NEXT.fetch_add(1, Ordering::Relaxed); }
    NUMBER.with(|n| *n)
}


/// The document, locked for one method (see Doc::lock).
struct DocGuard<'a> {
    guard: MutexGuard<'a, DocInner>,
    owner: &'a AtomicU64,
}
impl Deref for DocGuard<'_> {
    type Target = DocInner;
    fn deref(&self) -> &DocInner { &self.guard }
}
impl DerefMut for DocGuard<'_> {
    fn deref_mut(&mut self) -> &mut DocInner { &mut self.guard }
}
impl<'a> DocGuard<'a> {
    /// This guard, to carry through py.detach (see Detached).
    fn detached(self) -> Detached<'a> { Detached(self) }
}

/// A document guard carried into or out of py.detach: detach runs its closure on this thread, so the guard (and the
/// mutex it holds) never leaves the thread that took it.
struct Detached<'a>(DocGuard<'a>);
unsafe impl Send for Detached<'_> {}

impl Drop for DocGuard<'_> {
    fn drop(&mut self) {
        self.owner.store(0, Ordering::Release);
    }
}


impl Doc {
    /// Register a call's id (if it has one) with a token exit(id) can stop it with, and give the token the call's own
    /// time limit (if it has one: seconds, inf for none).
    fn begin_call(&self, id: Option<String>, timeout: Option<f64>) -> PyResult<(Option<CallToken>, CallEntry<'_>)> {
        let token = match timeout {
            None => CallToken::default(),
            Some(secs) if secs.is_nan() || secs < 0. => return Err(PyValueError::new_err("timeout must be a number of seconds (0 or more, or math.inf for no limit)")),
            Some(secs) if secs.is_infinite() => CallToken::with_limit(None),
            Some(secs) => CallToken::with_limit(Some(std::time::Duration::from_secs_f64(secs))),
        };
        let Some(id) = id else {
            return Ok((timeout.map(|_| token), CallEntry { calls: &self.calls, id: None }));
        };
        let mut calls = self.calls.lock().map_err(|_| PyRuntimeError::new_err("the document's calls are unavailable"))?;
        if calls.contains_key(&id) {
            return Err(PyValueError::new_err(format!("a call with the id '{id}' is already running")));
        }
        calls.insert(id.clone(), token.clone());
        Ok((Some(token), CallEntry { calls: &self.calls, id: Some(id) }))
    }

    /// The document's Python library functions.
    fn py_funcs(&self) -> PyResult<MutexGuard<'_, PyFuncs>> {
        self.py_funcs.lock().map_err(|_| PyRuntimeError::new_err("the document's library functions are unavailable"))
    }

    /// Run a call (`HostTask`) to its end, without the GIL, letting go of the document while it only waits (Ex. on the
    /// network or a timer): other threads' calls on the document run meanwhile. Between waits it keeps the document, so
    /// what a call does between them is whole (a busy call isn't cut in, Ex. in the middle of `self.count += 1`).
    fn drive<'a>(&'a self, py: Python<'_>, doc: DocGuard<'a>, task: &mut HostTask) -> PyResult<DocGuard<'a>> {
        // the whole call runs without the GIL: stepping, letting go of the document, waiting, and taking it back
        let doc = doc.detached();
        let held = py.detach(move || {
            let carried = doc; // the whole wrapper moves in (a closure would capture only its field)
            let mut doc = carried.0;
            let _driving = Driving::start(); // async library functions wait for this driver to run them
            loop {
                let graph = &mut doc.graph;
                let more = loop {
                    if task.step(graph) == 0 { break false; }
                    if task.idle() { break true; }
                };
                if !more { return doc.detached(); }
                drop(doc);
                if has_host_calls() {
                    // async library functions it waits on: run them now, with the document let go (so they can call
                    // back into it), then go on
                    run_host_calls();
                    doc = self.lock_detached();
                    continue;
                }
                // another thread waiting gets its turn: wait for it to take the document (bounded, in case it gave up)
                let start = std::time::Instant::now();
                while self.waiting.load(Ordering::Acquire) > 0 && self.owner.load(Ordering::Acquire) == 0
                    && start.elapsed() < std::time::Duration::from_millis(50) {
                    std::thread::sleep(std::time::Duration::from_micros(50));
                }
                // then sleep until what it waits on is set, its wake time comes, or it's stopped, and take it back
                wait_for(task);
                doc = self.lock_detached();
            }
        });
        Ok(held.0)
    }

    /// Take the document without the GIL (inside py.detach), waiting for the call that has it.
    fn lock_detached(&self) -> DocGuard<'_> {
        self.waiting.fetch_add(1, Ordering::AcqRel);
        let guard = self.inner.lock().unwrap_or_else(|poisoned| {
            // a panic during an earlier call: the document is still usable (as before the lock)
            self.inner.clear_poison();
            poisoned.into_inner()
        });
        self.waiting.fetch_sub(1, Ordering::AcqRel);
        self.owner.store(thread_number(), Ordering::Release);
        DocGuard { guard, owner: &self.owner }
    }

    /// Lock the document for a method. Another thread's call is waited for without the GIL (so the running call can
    /// take it back for a library function); a call back into the document from the thread already running one fails.
    fn lock<'a>(&'a self, py: Python<'_>) -> PyResult<DocGuard<'a>> {
        let me = thread_number();
        if self.owner.load(Ordering::Acquire) == me {
            return Err(PyRuntimeError::new_err("Already borrowed: this document is running a call on this thread (a library function can't call back into the document that called it)"));
        }
        if let Ok(guard) = self.inner.try_lock() {
            self.owner.store(me, Ordering::Release);
            return Ok(DocGuard { guard, owner: &self.owner });
        }
        // wait for the running call without the GIL (it may take the GIL for a library function)
        Ok(py.detach(|| self.lock_detached().detached()).0)
    }
}


#[pymethods]
impl Doc {
    #[new]
    /// Create a new document.
    fn new() -> Self {
        // a new document is an empty object: host paths (get, set, call) start at its main root
        let mut graph = Graph::default();
        graph.ensure_main_root();
        Self::with_graph(graph)
    }

    /// A copy of this document that's its own: the same objects and data (a change to one never shows in the other),
    /// sealed the same, with the same limits, network access, keys, library functions, and AI providers (in an AI
    /// host of its own). Library functions are shared, not copied: one that refers to this document still does.
    /// `copy.copy(doc)` and `copy.deepcopy(doc)` give the same copy.
    pub fn clone(&self, py: Python<'_>) -> PyResult<Doc> {
        let graph = self.lock(py)?.graph.duplicate().map_err(|error| PyValueError::new_err(error.to_string()))?;
        let copy = Self::with_graph(graph);
        // the copy's library table calls the same functions (it refers to them weakly), so the copy holds them too
        *copy.py_funcs()? = self.py_funcs()?.clone();
        // and its own AI host (calls in progress are this document's), with the same providers
        let host = self.ai_host.lock().map_err(|_| PyRuntimeError::new_err("the AI host state is poisoned"))?.as_ref().map(|host| host.clone_ref(py));
        if let Some(host) = host {
            for (name, provider) in host.bind(py).getattr("providers")?.cast_into::<PyDict>()?.iter() {
                copy.ai_provider(py, &name.extract::<String>()?, provider.unbind())?;
            }
        }
        Ok(copy)
    }

    fn __copy__(&self, py: Python<'_>) -> PyResult<Doc> {
        self.clone(py)
    }

    fn __deepcopy__(&self, py: Python<'_>, _memo: Bound<'_, PyAny>) -> PyResult<Doc> {
        self.clone(py)
    }

    /// Python's garbage collector: the Python objects this document holds (its library functions and AI host), so a
    /// function that refers back to the document (Ex. `doc.lib('App', 'x', lambda: doc.get('a'))`) is a cycle Python
    /// can collect. Never waits: something it can't look at right now (a call holding it) is skipped this time.
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        if let Ok(funcs) = self.py_funcs.try_lock() {
            for func in funcs.values() {
                visit.call(&**func)?;
            }
        }
        if let Ok(host) = self.ai_host.try_lock() {
            if let Some(host) = host.as_ref() {
                visit.call(host)?;
            }
        }
        Ok(())
    }

    /// Break a cycle the garbage collector found: let go of the Python objects this document holds.
    fn __clear__(&self) {
        if let Ok(mut funcs) = self.py_funcs.try_lock() { funcs.clear(); }
        if let Ok(mut host) = self.ai_host.try_lock() { *host = None; }
    }

    #[pyo3(signature = (path, start = None))]
    /// Get a value from this document by path with an optional starting object (string obj id).
    pub fn get<'py>(&self, py: Python<'py>, path: &str, start: Option<&Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        let mut doc = self.lock(py)?;
        let mut proc_env = ProcEnv::default();
        // always a main root to start from (an empty document, or one whose root was removed): never a missing self
        let main = doc.graph.ensure_main_root();
        proc_env.self_stack.push(main);
        if let Some(Val::Obj(start)) = start.map(|start| py_any_to_val(start, &doc.graph)) {
            proc_env.self_stack.push(start);
        }
        let path = doc.graph.host_path(path, proc_env.self_stack.last());
        let instruction: Arc<dyn Instruction> = Arc::new(Base::LoadVariable(path.into(), false, false));
        let _ = instruction.exec(&mut proc_env, &mut doc.graph); // don't care about res
        if let Some(var) = proc_env.stack.pop() {
            Ok(val_to_py(py, var.get()))
        } else {
            Ok(val_to_py(py, Val::Null))
        }
    }

    #[pyo3(signature = (path, value, start = None))]
    /// Set a value in this document by path with an optional starting object (string obj id).
    pub fn set<'py>(&self, py: Python<'_>, path: &str, value: &Bound<'py, PyAny>, start: Option<&Bound<'py, PyAny>>) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        let mut proc_env = ProcEnv::default();
        // always a main root to start from (an empty document, or one whose root was removed): never a missing self
        let main = doc.graph.ensure_main_root();
        proc_env.self_stack.push(main);
        if let Some(Val::Obj(start)) = start.map(|start| py_any_to_val(start, &doc.graph)) {
            proc_env.self_stack.push(start);
        }
        proc_env.stack.push(Variable::val(py_any_to_val(value, &doc.graph)));
        let path = doc.graph.host_path(path, proc_env.self_stack.last());
        let instruction: Arc<dyn Instruction> = Arc::new(Base::SetVariable(path.into()));
        match instruction.exec(&mut proc_env, &mut doc.graph) {
            Ok(_res) => Ok(true),
            Err(_err) => Ok(false)
        }
    }


    /*****************************************************************************
     * Runtime.
     *****************************************************************************/
    
    #[pyo3(signature = (attributes = None))]
    /// Run functions with the given attribute(s).
    /// Attribute defaults to #[main] if None.
    pub fn run(&self, py: Python<'_>, attributes: Option<&Bound<'_, PyAny>>) -> PyResult<String> {
        let mut doc = self.lock(py)?;
        let mut attrs = FxHashSet::default();
        let val;
        if let Some(v) = attributes {
            val = py_any_to_val(v, &doc.graph);
        } else {
            val = Val::Null;
        }
        match val {
            Val::Str(attribute) => {
                attrs.insert(attribute.to_string());
            },
            Val::List(vals) => {
                for val in *vals {
                    match val.read().deref() {
                        Val::Str(att) => { attrs.insert(att.to_string()); },
                        _ => {}
                    }
                }
            },
            Val::Set(set) => {
                for val in set {
                    match val.read().deref() {
                        Val::Str(att) => { attrs.insert(att.to_string()); },
                        _ => {}
                    }
                }
            },
            _ => {
                attrs.insert("main".into());
            }
        }
        // without the GIL while it runs: other Python threads go on (a library function takes it back while it runs),
        // and without the document while it waits (see drive)
        let mut task = HostTask::run(&mut doc.graph, &Some(attrs), true);
        let doc = self.drive(py, doc, &mut task)?;
        let res = task.report(&doc.graph);
        match res {
            Ok(res) => Ok(res),
            Err(err) => Err(PyValueError::new_err(err)),
        }
    }

    #[pyo3(signature = (path, args = None, close = None, timeout = None))]
    /// Call a function again and again, giving each value it returns as it comes, until it returns None: a call's
    /// output as it arrives (Ex. `ai.forward_next`, server-sent event text to write as it is). Stopping early (`close()`
    /// on the iterator, leaving a `with` block, or the iterator being dropped) calls the function `close` with the same
    /// arguments, when given, so what the call holds is freed (Ex. 'ai.forward_close'). A `timeout` (seconds, math.inf
    /// for none) is each call's time limit in place of set_max_execution_time's (Ex. for a model that pauses to think).
    /// Ex. `for chunk in doc.iterate('ai.forward_next', [call], close='ai.forward_close'): write(chunk)`
    pub fn iterate(slf: &Bound<'_, Self>, path: String, args: Option<Py<PyAny>>, close: Option<String>, timeout: Option<f64>) -> DocIter {
        DocIter { doc: slf.clone().unbind(), path, args, close, timeout, done: false }
    }

    #[pyo3(signature = (path, args = None, id = None, timeout = None))]
    /// Call a singular function in the document by path.
    /// Arguments are a list (Ex. `doc.call('total', [21])`), a single value, or omitted/None for no arguments.
    /// Give the call an `id` to be able to stop it from another thread with `exit(id)` (its result is None then).
    /// A `timeout` (seconds, math.inf for none) is this call's time limit in place of set_max_execution_time's.
    pub fn call<'py>(&self, py: Python<'py>, path: &str, args: Option<&Bound<'py, PyAny>>, id: Option<String>, timeout: Option<f64>) -> PyResult<Bound<'py, PyAny>> {
        let (stop, _entry) = self.begin_call(id, timeout)?;
        let mut doc = self.lock(py)?;
        let mut arguments = vec![];
        match args.map(|args| py_any_to_val(args, &doc.graph)).unwrap_or(Val::Null) {
            Val::List(vals) => {
                for val in *vals {
                    arguments.push(val.read().clone());
                }
            },
            Val::Null |
            Val::Void => { /* None value. */ },
            val => {
                arguments.push(val);
            }
        }
        // without the GIL while it runs: other Python threads go on (Ex. a server answering this call's Http::fetch, or
        // a thread receiving on a socket); a library function takes it back while it runs. And without the document
        // while it waits (see drive), so other threads' calls on it go on too.
        let mut task = HostTask::call(&mut doc.graph, path, arguments);
        if let Some(stop) = stop { task.set_stop(stop); }
        let mut doc = self.drive(py, doc, &mut task)?;
        let res = task.result(&mut doc.graph);
        match res {
            Ok(res) => Ok(val_to_py(py, res)),
            Err(err) => Err(call_error(py, &err))
        }
    }

    #[pyo3(signature = (node = None))]
    /// Run the document's #[load] functions (in node and the objects in it, an object path or ID, or the whole
    /// document), which bring in its dependencies (Ex. with import), and wait for them. Returns how many ran. Call it
    /// after parsing; it's safe to call again (imports already there aren't fetched).
    pub fn load(&self, py: Python<'_>, node: Option<&Bound<'_, PyAny>>) -> PyResult<i64> {
        let mut doc = self.lock(py)?;
        let context = match node.map(|node| py_any_to_val(node, &doc.graph)).unwrap_or(Val::Null) {
            Val::Null | Val::Void => None,
            Val::Obj(node) if node.node_exists(&doc.graph) => Some(node),
            Val::Str(path) => match doc.graph.host_node(&path) {
                Some(node) => Some(node),
                None => return Err(PyValueError::new_err(format!("object '{path}' not found"))),
            },
            _ => return Err(PyValueError::new_err("node must be an object path or ID")),
        };
        // without the GIL while it runs (see call): imports fetch, and a server in this process may be answering
        let graph = &mut doc.graph;
        let res = py.detach(move || graph.load(context));
        match res {
            Ok(Val::Num(num)) => Ok(num.int()),
            Ok(other) => Err(PyValueError::new_err(format!("load returned {other:?}"))),
            Err(err) => Err(PyValueError::new_err(err.to_string()))
        }
    }

    #[pyo3(signature = (src, args = None, node = None, id = None, timeout = None))]
    /// Call a function from Stof source without adding it to the document (Ex. a one-off script or check).
    /// The source's first function runs as if it were defined on node (an object path or ID, the root by
    /// default), and everything the source declares is removed after the call.
    /// Give the call an `id` to be able to stop it from another thread with `exit(id)`, and a `timeout` like `call`.
    /// Ex. `doc.call_source('fn total(qty: int) -> float { self.price * qty }', [3])`
    pub fn call_source<'py>(&self, py: Python<'py>, src: &str, args: Option<&Bound<'py, PyAny>>, node: Option<&Bound<'py, PyAny>>, id: Option<String>, timeout: Option<f64>) -> PyResult<Bound<'py, PyAny>> {
        let (stop, _entry) = self.begin_call(id, timeout)?;
        let mut doc = self.lock(py)?;
        let mut arguments = vec![];
        match args.map(|args| py_any_to_val(args, &doc.graph)).unwrap_or(Val::Null) {
            Val::List(vals) => {
                for val in *vals {
                    arguments.push(val.read().clone());
                }
            },
            Val::Null |
            Val::Void => { /* None value. */ },
            val => {
                arguments.push(val);
            }
        }
        let context = match node.map(|node| py_any_to_val(node, &doc.graph)).unwrap_or(Val::Null) {
            Val::Null | Val::Void => None,
            Val::Obj(node) if node.node_exists(&doc.graph) => Some(node),
            Val::Str(path) => match doc.graph.host_node(&path) {
                Some(node) => Some(node),
                None => return Err(PyValueError::new_err(format!("object '{path}' not found"))),
            },
            _ => return Err(PyValueError::new_err("node must be an object path or ID")),
        };
        // without the GIL while it runs, and without the document while it waits (see call)
        let mut task = HostTask::call_source(&mut doc.graph, src, context, arguments).map_err(|err| PyValueError::new_err(err.to_string()))?;
        if let Some(stop) = stop { task.set_stop(stop); }
        let mut doc = self.drive(py, doc, &mut task)?;
        let res = task.result(&mut doc.graph);
        match res {
            Ok(res) => Ok(val_to_py(py, res)),
            Err(err) => Err(call_error(py, &err))
        }
    }

    #[pyo3(signature = (path, shallow = false))]
    /// Remove a field, function, or object by path (Ex. "config.staging"), like drop() in Stof.
    /// A field that holds an object drops the object too, unless shallow (then only the field is removed).
    /// Returns whether anything was removed.
    pub fn remove(&self, py: Python<'_>, path: &str, shallow: bool) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        Ok(doc.graph.remove(path, shallow))
    }


    /*****************************************************************************
     * Interop
     *****************************************************************************/
    
    /// Give this document file system and environment access: the fs library, env functions, and file
    /// imports. Off by default, so a document can only read and change itself.
    pub fn allow_system(&self, py: Python<'_>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_system();
        Ok(())
    }

    /// Give this document network access (the Http library). Off by default.
    pub fn allow_http(&self, py: Python<'_>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_http();
        Ok(())
    }

    /// Let documents allowed any host (allow_http) reach this machine and private networks too (off by default).
    pub fn allow_private_network(&self, py: Python<'_>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_private_network();
        Ok(())
    }

    /// Give this document network access to these hosts only: requests (and redirects) to any other host fail.
    /// An entry is a host name (any port, Ex. "api.example.com") or a host and port ("localhost:8080").
    pub fn allow_http_hosts(&self, py: Python<'_>, hosts: Vec<String>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_http_hosts(hosts);
        Ok(())
    }

    /// Stop allowing these hosts (listed with allow_http_hosts): requests to them fail from now on. Removing every
    /// listed host leaves none allowed. Returns False when any host is allowed (allow_http without a list).
    pub fn disallow_http_hosts(&self, py: Python<'_>, hosts: Vec<String>) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        Ok(doc.graph.disallow_http_hosts(hosts))
    }

    /// Give this document a key for HTTP requests (Ex. an API key) that its code can use but not read: Http::secret(name)
    /// in Stof gives a placeholder, and the key goes in its place in a request's headers (or bearer), only for these
    /// hosts. A request carrying it anywhere else fails. Calling it again with the same name replaces it.
    /// Ex. `doc.secret('anthropic', os.environ['ANTHROPIC_API_KEY'], ['api.anthropic.com'])`
    pub fn secret(&self, py: Python<'_>, name: &str, key: &str, hosts: Vec<String>) -> PyResult<()> {
        if !crate::model::http::secret_name(name) {
            return Err(PyValueError::new_err(format!("'{name}' isn't a key name (letters, digits, '_', '-', and '.')")));
        }
        let mut doc = self.lock(py)?;
        doc.graph.http_secret(name, key, hosts);
        Ok(())
    }

    /// Open a keyring (Keyring.seal / Doc.seal_keyring) with any one of these unlock keys, and give this document its
    /// keys as secret() does: code uses them with Http::secret(name), for their own hosts only, and never sees them.
    /// Returns the keys' names. Raises ValueError when none of the unlock keys opens it.
    /// Ex. `doc.keyring(os.environ['STOF_KEYRING'], unlock_keys)`
    pub fn keyring(&self, py: Python<'_>, keyring: &str, unlock: Vec<String>) -> PyResult<Vec<String>> {
        let mut doc = self.lock(py)?;
        doc.graph.http_keyring(keyring, &unlock).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// Stop a running call by the id it was given (call(.., id=...)), from any thread: its processes end at their next
    /// step, the streams it opened close, and the call returns None. Returns whether a call with that id was running.
    /// Doesn't wait for the document's lock, so it works while that call holds it.
    pub fn exit(&self, id: &str) -> PyResult<bool> {
        let calls = self.calls.lock().map_err(|_| PyRuntimeError::new_err("the document's calls are unavailable"))?;
        let stopped = calls.get(id).is_some_and(|token| { token.stop(); true });
        if stopped { wake_all_waiters(); } // it may be asleep, waiting: it ends at its next step
        Ok(stopped)
    }

    /// Remove a key given with secret: requests that use it fail from now on. Returns whether there was one.
    pub fn remove_secret(&self, py: Python<'_>, name: &str) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        Ok(doc.graph.remove_http_secret(name))
    }

    /// Elements the html format may write (Ex. the components your page renders): only these, instead of the
    /// standard HTML elements and custom elements. Documents can't change it. Calling it again adds elements.
    pub fn allow_html_tags(&self, py: Python<'_>, tags: Vec<String>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_html_tags(tags);
        Ok(())
    }

    /// Attributes the html format writes only when allowed: style, action, and formaction (off by default).
    /// Documents can't change it. Calling it again adds attributes.
    pub fn allow_html_attributes(&self, py: Python<'_>, attributes: Vec<String>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.allow_html_attributes(attributes);
        Ok(())
    }

    #[pyo3(signature = (keep = true))]
    /// Keep each function's source text from now on (off by default), so the readable `stof` export writes
    /// functions as Stof. It costs the memory of the text.
    pub fn keep_source(&self, py: Python<'_>, keep: bool) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.keep_source(keep);
        Ok(())
    }

    #[pyo3(signature = (quiet = true))]
    /// Print nothing to the console (off by default): no parse warnings, test progress, or pln/err/dbg output.
    /// Results and errors still come back (Ex. `test` still returns its report).
    pub fn quiet(&self, py: Python<'_>, quiet: bool) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.quiet(quiet);
        Ok(())
    }

    /// How long a call can run, in seconds, before it fails with an execution timeout (None for no limit).
    /// Defaults to 120 (2 minutes).
    pub fn set_max_execution_time(&self, py: Python<'_>, seconds: Option<f64>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.max_execution_time = seconds.map(|seconds| std::time::Duration::from_secs_f64(seconds.max(0.)));
        Ok(())
    }

    /// How much memory a call can use, in bytes, before it fails with a memory limit error (None for no limit).
    /// Defaults to 268,435,456 (256 MB).
    pub fn set_max_memory(&self, py: Python<'_>, bytes: Option<usize>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.max_memory = bytes;
        Ok(())
    }

    #[pyo3(signature = (lib, name, func, is_async = false))]
    /// Add a Python function as a library function: doc.lib('App', 'total', fn) is App.total(..) in Stof. It belongs
    /// to this document and runs with the GIL on the thread making the call. It can call other documents, but not the
    /// one that called it (that raises), unless it's async (is_async=True: `await App.total(..)` in Stof). An async
    /// function runs while its call waits for it, with the document let go, so it can call back into it (get, set,
    /// call) and other threads' calls run meanwhile.
    pub fn lib(&self, py: Python<'_>, lib: &str, name: &str, func: Py<PyAny>, is_async: bool) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        let mut funcs = self.py_funcs()?;
        set_py_lib_func(&mut doc.graph, &mut funcs, lib, name, func, is_async);
        Ok(())
    }


    /// Give this document the AI package (@formata/ai: the Ai type, McpServer, and the adapters; see its README), so
    /// its code can use them: as the root object AiPackage now, and with `import '@formata/ai'` in what you parse
    /// after (a document has it once). It's built into this module: nothing to install or fetch. Call it before
    /// parsing code that uses its types.
    pub fn ai(&self, py: Python<'_>) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.load_ai().map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[pyo3(signature = (name, provider))]
    /// Add a model provider that runs in Python, for the @formata/ai package: a provider with `'adapter': 'host'`
    /// (and `'host': name`, or the same name) calls it. `provider` takes the call (a dict: `provider`, `model`,
    /// `stream`, and `request`, the request as the hooks left it) and gives its events in the common format (a list,
    /// or any iterable, Ex. a generator yielding them as they arrive). An exception is an error of the kind 'server';
    /// give an error event (`{'type': 'error', 'error': {'kind': .., 'message': .., 'retry': ..}}`) to say more.
    /// The first call gives the document the AiHost library (open, next, close), which the host adapter uses.
    pub fn ai_provider(&self, py: Python<'_>, name: &str, provider: Py<PyAny>) -> PyResult<()> {
        let host = {
            let mut slot = self.ai_host.lock().map_err(|_| PyRuntimeError::new_err("the AI host state is poisoned"))?;
            if slot.is_none() {
                let code = std::ffi::CString::new(include_str!("ai_host.py")).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
                let module = PyModule::from_code(py, &code, c"stof_ai_host.py", c"stof_ai_host")?;
                let host = module.getattr("AiHost")?.call0()?;
                let mut doc = self.lock(py)?;
                let mut funcs = self.py_funcs()?;
                for func in ["open", "next", "close"] {
                    set_py_lib_func(&mut doc.graph, &mut funcs, "AiHost", func, host.getattr(func)?.unbind(), false);
                }
                *slot = Some(host.unbind());
            }
            slot.as_ref().map(|host| host.clone_ref(py)).unwrap()
        };
        host.bind(py).getattr("providers")?.set_item(name, provider)?;
        Ok(())
    }


    #[pyo3(signature = (server, secret, redirect_uri, authorize, challenge = None, client_id = None, client_secret = None, client_name = "Stof", scope = None))]
    /// Log in to an MCP server with OAuth (for the @formata/ai package's McpServer), and give this document the access
    /// token as the key `secret` for that server's host. You open the browser: `authorize(url)` shows the login page
    /// and returns the URL the browser was sent back to (Ex. from a local server at `redirect_uri`). It finds the
    /// server's authorization server, gets a client id (`client_id` as given, a Client ID Metadata Document URL, or
    /// registration), logs in with PKCE, checks the answer, and gets the tokens: a dict to keep (it's secret) and
    /// refresh with mcp_refresh. Pass an McpServer auth error's `challenge` if you have one.
    pub fn mcp_login<'py>(slf: &Bound<'py, Self>, server: &str, secret: &str, redirect_uri: &str, authorize: Py<PyAny>, challenge: Option<Py<PyAny>>, client_id: Option<String>, client_secret: Option<String>, client_name: &str, scope: Option<String>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        mcp_auth(py)?.getattr("login")?.call1((slf, server, secret, redirect_uri, authorize, challenge, client_id, client_secret, client_name, scope))
    }

    /// Get a new access token with the refresh token in `tokens` (mcp_login's), as the key `secret`.
    pub fn mcp_refresh<'py>(slf: &Bound<'py, Self>, secret: &str, tokens: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        mcp_auth(py)?.getattr("refresh")?.call1((slf, secret, tokens))
    }


    /*****************************************************************************
     * I/O
     *****************************************************************************/
    
    #[pyo3(signature = (stof, node = None, profile = "prod"))]
    /// Parse some Stof into this document. Profile "untrusted" is for source from somewhere else: declarations only
    /// (nothing runs while it's parsed, no imports, no #[type]s); parse it into a fresh object, then seal that object
    /// confined before calling it.
    pub fn parse(&self, py: Python<'_>, stof: &str, node: Option<&Bound<'_, PyAny>>, profile: &str) -> PyResult<bool> {
        self.string_import(py, stof, "stof", node, profile)
    }
    
    #[pyo3(signature = (src, format = "stof", node = None, profile = "prod"))]
    /// String import, using a format of choice.
    pub fn string_import(&self, py: Python<'_>, src: &str, format: &str, node: Option<&Bound<'_, PyAny>>, profile: &str) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        let val;
        if let Some(node) = node {
            val = py_any_to_val(node, &doc.graph);
        } else {
            val = Val::Null;
        }

        let mut parse_node = doc.graph.ensure_main_root();
        match val {
            Val::Obj(node) => {
                if node.node_exists(&doc.graph) {
                    parse_node = node;
                } else {
                    return Ok(false);
                }
            },
            Val::Null |
            Val::Void => {},
            Val::Str(path) => {
                // a path to an object (Ex. 'plugins.weather'): an error when there's none, never a quiet no-op
                match doc.graph.host_object(&path) {
                    Some(node) => parse_node = node,
                    None => return Err(PyValueError::new_err(format!("there's no object at '{path}' to parse into"))),
                }
            },
            _ => {
                return Ok(false);
            }
        }

        let profile = match profile {
            "prod" => Profile::prod(),
            "test" => Profile::test(),
            "prod_docs" => Profile::docs(false),
            "untrusted" => Profile::untrusted(),
            "docs" => Profile::docs(true),
            _ => Profile::default(),
        };

        match doc.graph.string_import(format, src, Some(parse_node), &profile) {
            Ok(_) => Ok(true),
            Err(err) => Err(PyValueError::new_err(err.to_string()))
        }
    }

    #[pyo3(signature = (bytes, format = "bstf", node = None, profile = "prod"))]
    /// Binary import, using a format of choice.
    pub fn binary_import(&self, py: Python<'_>, bytes: &Bound<'_, PyAny>, format: &str, node: Option<&Bound<'_, PyAny>>, profile: &str) -> PyResult<bool> {
        let mut doc = self.lock(py)?;
        let val;
        if let Some(node) = node {
            val = py_any_to_val(node, &doc.graph);
        } else {
            val = Val::Null;
        }

        let mut parse_node = doc.graph.ensure_main_root();
        match val {
            Val::Obj(node) => {
                if node.node_exists(&doc.graph) {
                    parse_node = node;
                } else {
                    return Ok(false);
                }
            },
            Val::Null |
            Val::Void => {},
            Val::Str(path) => {
                // a path to an object (Ex. 'plugins.weather'): an error when there's none, never a quiet no-op
                match doc.graph.host_object(&path) {
                    Some(node) => parse_node = node,
                    None => return Err(PyValueError::new_err(format!("there's no object at '{path}' to parse into"))),
                }
            },
            _ => {
                return Ok(false);
            }
        }

        let profile = match profile {
            "prod" => Profile::prod(),
            "test" => Profile::test(),
            "prod_docs" => Profile::docs(false),
            "untrusted" => Profile::untrusted(),
            "docs" => Profile::docs(true),
            _ => Profile::default(),
        };

        let bin;
        match py_any_to_val(bytes, &doc.graph) {
            Val::Blob(by) => bin = by,
            _ => { return Err(PyValueError::new_err("Stof binary import requires a binary 'bytes' argument")) }
        }

        match doc.graph.binary_import(format, bin, Some(parse_node), &profile) {
            Ok(_) => Ok(true),
            Err(err) => Err(PyValueError::new_err(err.to_string()))
        }
    }

    #[pyo3(signature = (path, fields = false, digest = None, public_key = None, signature = None, removable = false, reads = None, hosts = None, libs = None, time = None, calls = None, writes = None, memory = None))]
    /// Seal an object (path, or a type as "<Name>") and everything under it: its functions can be called but not
    /// changed. With fields, its fields are frozen too. With digest, only if its digest is that; with public_key and
    /// signature, only if the digest is signed by that key (a signature under "stof/seal": Doc.sign(secret,
    /// "stof/seal", digest)). With removable, it can still be removed whole. With reads (paths, looked up each time
    /// the part is entered), its code reaches only itself and those objects; with hosts, its Http.fetch reaches only
    /// those hosts; with libs, it calls only those libraries (host libraries included); with time (ms), it runs for
    /// at most that long each time it's entered; with calls (function paths), those functions are its gates: it may
    /// call them, and they run unconfined; with writes (paths), it may change those objects too;
    /// with memory (bytes), what it holds from call to call and uses while it runs stays under that. Returns the digest.
    pub fn seal(&self, py: Python<'_>, path: &str, fields: bool, digest: Option<&str>, public_key: Option<&str>, signature: Option<&str>, removable: bool, reads: Option<Vec<String>>, hosts: Option<Vec<String>>, libs: Option<Vec<String>>, time: Option<f64>, calls: Option<Vec<String>>, writes: Option<Vec<String>>, memory: Option<f64>) -> PyResult<String> {
        let mut doc = self.lock(py)?;
        let calls = match calls {
            Some(paths) => Some(doc.graph.seal_calls(&paths).map_err(|error| PyValueError::new_err(error.to_string()))?),
            None => None,
        };
        let time = match time {
            Some(ms) if !(ms > 0.0) || !ms.is_finite() => return Err(PyValueError::new_err("sealed: seal time must be more than 0 ms")),
            Some(ms) => Some(web_time::Duration::from_micros((ms * 1000.0) as u64)),
            None => None,
        };
        let memory = memory.map(crate::model::seal::seal_memory).transpose().map_err(|error| PyValueError::new_err(error.to_string()))?;
        let options = crate::model::seal::SealOptions { fields, removable, reads, writes, hosts, libs, time, memory, calls };
        let res = match (public_key, signature) {
            (Some(key), Some(signature)) => {
                if let Some(expected) = digest {
                    let actual = doc.graph.digest_path(path, fields).map_err(|e| PyValueError::new_err(e.to_string()))?;
                    if !actual.eq_ignore_ascii_case(expected.trim()) {
                        return Err(PyValueError::new_err(format!("sealed: {path} isn't what was expected: its digest is {actual}, not {expected}")));
                    }
                }
                doc.graph.seal_signed_with(path, &options, key, signature)
            },
            (None, None) => doc.graph.seal_path_with(path, &options, digest),
            _ => return Err(PyValueError::new_err("a signature needs both a public key and a signature")),
        };
        res.map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// Unseal an object that seal sealed (path, or a type as "<Name>").
    pub fn unseal(&self, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut doc = self.lock(py)?;
        doc.graph.unseal_path(path).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[pyo3(signature = (path, fields = false))]
    /// The seal digest of an object (path, or a type as "<Name>"), with its fields' values when fields.
    pub fn digest(&self, py: Python<'_>, path: &str, fields: bool) -> PyResult<String> {
        let doc = self.lock(py)?;
        doc.graph.digest_path(path, fields).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// How an object (path, or a type as "<Name>") is sealed: a dict with part, fields, removable, and confined (a
    /// list of {reads, hosts}), or None when it isn't sealed.
    pub fn sealed<'py>(&self, py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyAny>> {
        let doc = self.lock(py)?;
        let info = doc.graph.seal_info_path(path).map_err(|error| PyValueError::new_err(error.to_string()))?;
        match info {
            Some(info) => py.import("json")?.call_method1("loads", (info.to_json(&doc.graph).to_string(),)),
            None => Ok(py.None().into_bound(py)),
        }
    }

    #[staticmethod]
    /// A new unlock key for keyrings (AGE-SECRET-KEY-PQ-1..., an age post-quantum identity). Keep it apart from the
    /// keyring; seal keyrings to Doc.unlock_public(key).
    pub fn unlock_key() -> String {
        crate::model::keyring::unlock_key()
    }

    #[staticmethod]
    /// The public half (age1pq1...) of an unlock key: what a keyring is sealed to.
    pub fn unlock_public(unlock: &str) -> PyResult<String> {
        crate::model::keyring::unlock_public(unlock).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[staticmethod]
    /// Seal keys into a keyring (one line of text) that any one of these unlock keys opens: `recipients` are their
    /// public halves (Doc.unlock_public), and `keys` has each key by name with the hosts it may go to.
    /// Ex. `Doc.seal_keyring([public], {'openai': {'key': os.environ['OPENAI_API_KEY'], 'hosts': ['api.openai.com']}})`
    pub fn seal_keyring(py: Python<'_>, recipients: Vec<String>, keys: &Bound<'_, PyDict>) -> PyResult<String> {
        let json: String = py.import("json")?.call_method1("dumps", (keys,))?.extract()?;
        let keys: std::collections::BTreeMap<String, crate::model::keyring::KeyringEntry> = serde_json::from_str(&json)
            .map_err(|_| PyValueError::new_err("seal_keyring needs each key as {'key': str, 'hosts': [str]}"))?;
        crate::model::keyring::seal_keyring(&recipients, keys).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[staticmethod]
    /// A new secret key (base64, 32 bytes from the system's secure random source). Share only its public key.
    pub fn generate_key() -> String {
        crate::model::seal::generate_key()
    }

    #[staticmethod]
    /// The public key (base64) for a secret key.
    pub fn public_key(secret_key: &str) -> PyResult<String> {
        crate::model::seal::public_key(secret_key).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[staticmethod]
    /// Sign a message (str as UTF-8, or bytes) under a context (Ex. "orders/v1") with a secret key: the signature
    /// (base64). It verifies only under the same context (documents: Key.verify(public, context, message, sig)).
    pub fn sign(secret_key: &str, context: &str, message: &Bound<'_, PyAny>) -> PyResult<String> {
        let bytes = py_message_bytes(message)?;
        crate::model::seal::sign(secret_key, context, &bytes).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[staticmethod]
    /// Is this a signature over this message (str or bytes), under this context, by this public key?
    pub fn verify(public_key: &str, context: &str, message: &Bound<'_, PyAny>, signature: &str) -> PyResult<bool> {
        let bytes = py_message_bytes(message)?;
        Ok(crate::model::seal::verify(public_key, context, &bytes, signature))
    }

    #[staticmethod]
    /// The fields and functions in a Stof text: a list of dicts with kind ("field" or "fn"), path, name, object,
    /// line, col, and value (its source).
    pub fn outline<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyAny>> {
        let defs = crate::parser::edit::outline(text).map_err(|error| PyValueError::new_err(error.to_string()))?;
        let json = crate::parser::edit::outline_json(text, &defs).to_string();
        py.import("json")?.call_method1("loads", (json,))
    }

    #[staticmethod]
    /// Edit a Stof text in place: a list of edits like {"set": "a.b", "value": 1}, {"set": "a.b", "stof": "1GB"},
    /// {"set_fn": "a.f", "stof": "fn f() {}"}, {"remove": "a.b"}, or {"rename": "a.b", "to": "c"}.
    pub fn edit<'py>(py: Python<'py>, text: &str, edits: &Bound<'py, PyAny>) -> PyResult<String> {
        let edits: String = py.import("json")?.call_method1("dumps", (edits,))?.extract()?;
        crate::parser::edit::edit_json(text, &edits).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    #[pyo3(signature = (format = "json", node = None))]
    /// String export, using a format of choice.
    pub fn string_export(&self, py: Python<'_>, format: &str, node: Option<&Bound<'_, PyAny>>) -> PyResult<String> {
        let mut doc = self.lock(py)?;
        let val;
        if let Some(node) = node {
            val = py_any_to_val(node, &doc.graph);
        } else {
            val = Val::Null;
        }

        let exp_node;
        match val {
            Val::Obj(node) => {
                if node.node_exists(&doc.graph) {
                    exp_node = node;
                } else {
                    return Err(PyValueError::new_err("export node not found"));
                }
            },
            Val::Null |
            Val::Void => {
                if let Some(root) = doc.graph.main_root() {
                    exp_node = root;
                } else {
                    return Err(PyValueError::new_err("export node not found"));
                }
            },
            // a path, like get, set, and call take (Ex. "config.production")
            Val::Str(path) => {
                match doc.graph.host_node(&path) {
                    Some(node) => exp_node = node,
                    None => return Err(PyValueError::new_err("export node not found")),
                }
            },
            _ => {
                return Err(PyValueError::new_err("export node not found"));
            }
        }
        match doc.graph.stringify(format, Some(exp_node)) { // calls computed values (Ex. #[attr] functions in html)
            Ok(val) => Ok(val),
            Err(err) => Err(PyValueError::new_err(err.to_string()))
        }
    }

    #[pyo3(signature = (format = "bstf", node = None))]
    /// Binary export, using a format of choice (the main root by default).
    pub fn binary_export<'py>(&self, py: Python<'py>, format: &str, node: Option<&Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        let mut doc = self.lock(py)?;
        let val = node.map(|node| py_any_to_val(node, &doc.graph)).unwrap_or(Val::Null);
        let exp_node;
        match val {
            Val::Obj(node) => {
                if node.node_exists(&doc.graph) {
                    exp_node = node;
                } else {
                    return Err(PyValueError::new_err("export node not found"));
                }
            },
            Val::Null |
            Val::Void => {
                if let Some(root) = doc.graph.main_root() {
                    exp_node = root;
                } else {
                    return Err(PyValueError::new_err("export node not found"));
                }
            },
            // a path, like get, set, and call take (Ex. "config.production")
            Val::Str(path) => {
                match doc.graph.host_node(&path) {
                    Some(node) => exp_node = node,
                    None => return Err(PyValueError::new_err("export node not found")),
                }
            },
            _ => {
                return Err(PyValueError::new_err("export node not found"));
            }
        }
        match doc.graph.blobify(format, Some(exp_node)) { // calls computed values (Ex. #[attr] functions in html)
            Ok(val) => Ok(val_to_py(py, Val::Blob(val))),
            Err(err) => Err(PyValueError::new_err(err.to_string()))
        }
    }
}


#[pyclass]
/// What `Doc.iterate` gives: an iterator over a function's results until it returns None (also a context manager).
pub struct DocIter {
    doc: Py<Doc>,
    path: String,
    args: Option<Py<PyAny>>,
    close: Option<String>,
    timeout: Option<f64>,
    done: bool,
}

impl DocIter {
    /// Stop early: call the close function (once), unless the results already ended.
    fn finish(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.done { return Ok(()); }
        self.done = true;
        if let Some(close) = self.close.clone() {
            let args = self.args.as_ref().map(|args| args.bind(py).clone());
            self.doc.get().call(py, &close, args.as_ref(), None, self.timeout)?;
        }
        Ok(())
    }
}

#[pymethods]
impl DocIter {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if self.done { return Ok(None); }
        let args = self.args.as_ref().map(|args| args.bind(py).clone());
        let value = match self.doc.get().call(py, &self.path, args.as_ref(), None, self.timeout) {
            Ok(value) => value,
            Err(error) => {
                let _ = self.finish(py); // an error ends it: free what the call holds
                return Err(error);
            },
        };
        if value.is_none() {
            self.done = true;
            return Ok(None);
        }
        Ok(Some(value))
    }

    /// Stop early, calling the close function (once). Nothing to do once the results ended.
    fn close(&mut self, py: Python<'_>) -> PyResult<()> {
        self.finish(py)
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[pyo3(signature = (*_exc))]
    fn __exit__(&mut self, py: Python<'_>, _exc: &Bound<'_, pyo3::types::PyTuple>) -> PyResult<bool> {
        self.finish(py)?;
        Ok(false)
    }
}

impl Drop for DocIter {
    fn drop(&mut self) {
        if self.done || self.close.is_none() { return; }
        Python::attach(|py| { let _ = self.finish(py); });
    }
}


pyo3::create_exception!(pystof, StofError, PyValueError, "A Stof call that failed (Doc.call, Doc.call_source): its message says why, and `value` is what the document threw, when it failed because something threw (Ex. `throw({'kind': 'denied', 'message': 'out of budget'})`), else None. It's a ValueError, as these failures were before.");


/// A failed call as a Python StofError: the message the call failed with, and `value`, what the document threw (None
/// when it failed some other way).
fn call_error(py: Python<'_>, err: &crate::runtime::Error) -> PyErr {
    let error = StofError::new_err(err.to_string());
    let value = match err.thrown() {
        Some(val) => val_to_py(py, val).unbind(),
        None => py.None(),
    };
    let _ = error.value(py).setattr("value", value);
    error
}


#[pymodule]
/// Python module implemented in Rust.
/// Name must match the lib name in Cargo.toml
mod pystof {
    #[pymodule_export]
    use super::{Doc, DocIter, StofError};
}


/// The MCP login module (mcp_auth.py, run from the code compiled in).
fn mcp_auth(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = std::ffi::CString::new(include_str!("mcp_auth.py")).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
    PyModule::from_code(py, &code, c"stof_mcp_auth.py", c"stof_mcp_auth")
}


/// A message's bytes: a str's UTF-8, or bytes.
fn py_message_bytes(message: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    if let Ok(text) = message.extract::<String>() { return Ok(text.into_bytes()); }
    if let Ok(bytes) = message.extract::<Vec<u8>>() { return Ok(bytes); }
    Err(PyValueError::new_err("a message must be a str or bytes (the exact bytes that are signed)"))
}
