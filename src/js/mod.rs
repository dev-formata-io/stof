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

mod value;
mod func;
use std::{cell::RefCell, ops::Deref, sync::Arc};

use bytes::Bytes;
use js_sys::Uint8Array;
use rustc_hash::{FxHashMap, FxHashSet};
use wasm_bindgen::prelude::*;
use crate::{js::{func::StofFunc, value::to_graph_value}, model::{Graph, NodeRef, Profile, http::sse::SseState, import::parse_json_object_value, seal::SealOptions}, runtime::{CallToken, HostTask, Runtime, Val, Variable, instruction::Instruction, instructions::Base, proc::ProcEnv}};


// Workaround for Wasm-Pack Error
#[cfg(target_family = "wasm")]
mod wasm_workaround {
    unsafe extern "C" {
        pub(super) fn __wasm_call_ctors();
    }
}
#[wasm_bindgen(start)]
fn start() {
    // stof::data::field::_::__ctor::h5fcded453a464929: Read a negative address value from the stack. Did we run out of memory?
    #[cfg(target_family = "wasm")]
    unsafe { wasm_workaround::__wasm_call_ctors() };
    console_error_panic_hook::set_once();
}


thread_local! {
    /// The host's wake listener (stofWakeListener): told the ID of each wake reference the engine sets.
    static WAKE_LISTENER: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

/// The engine's wake hook in a browser or JS runtime: tell the host's listener which wake reference was set.
fn wake_listener(id: usize) {
    WAKE_LISTENER.with(|listener| {
        if let Some(listener) = listener.borrow().as_ref() {
            let _ = listener.call1(&JsValue::NULL, &JsValue::from_f64(id as f64));
        }
    });
}

#[wasm_bindgen(js_name = stofWakeListener)]
/// Set the function told the ID of each wake reference the engine sets (a host promise settled, a stream got data):
/// the host wakes the calls waiting on it (see `Stof::waits`). It must not call back into the engine.
pub fn stof_wake_listener(listener: js_sys::Function) {
    WAKE_LISTENER.with(|current| *current.borrow_mut() = Some(listener));
    crate::runtime::set_wake_hook(Some(wake_listener));
}

/// A failed call as a JavaScript Error (doc.ts gives it the StofError class): the message the call failed with, and
/// `value`, what the document threw, when it failed because something threw (undefined otherwise), as call results
/// come (maps are Maps).
fn call_error(err: &crate::runtime::Error) -> JsValue {
    let error = js_sys::Error::new(&err.to_string());
    error.set_name("StofError");
    let value = err.thrown().map(JsValue::from).unwrap_or(JsValue::UNDEFINED);
    let _ = js_sys::Reflect::set(&error, &"value".into(), &value);
    error.into()
}

#[wasm_bindgen(js_name = stofOutline)]
/// The fields and functions in a Stof text, as JSON (see `parser::edit::outline_json`).
pub fn stof_outline(text: &str) -> Result<String, String> {
    let defs = crate::parser::edit::outline(text).map_err(|error| error.to_string())?;
    Ok(crate::parser::edit::outline_json(text, &defs).to_string())
}

#[wasm_bindgen(js_name = stofUnlockKey)]
/// A new unlock key for keyrings (`AGE-SECRET-KEY-PQ-1...`).
pub fn stof_unlock_key() -> String {
    crate::model::keyring::unlock_key()
}

#[wasm_bindgen(js_name = stofUnlockPublic)]
/// The public half (`age1pq1...`) of an unlock key.
pub fn stof_unlock_public(unlock: &str) -> Result<String, String> {
    crate::model::keyring::unlock_public(unlock).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = stofSealKeyring)]
/// Seal keys (JSON: `{ name: { key, hosts } }`) into a keyring for these public halves of unlock keys.
pub fn stof_seal_keyring(recipients: Vec<String>, keys: &str) -> Result<String, String> {
    let keys = serde_json::from_str(keys).map_err(|_| "sealKeyring needs each key as { key: string, hosts: string[] }".to_string())?;
    crate::model::keyring::seal_keyring(&recipients, keys).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = stofOpenKeyring)]
/// Open a keyring with any one of these unlock keys: its keys as JSON (`{ name: { key, hosts } }`), for StofDoc.keyring
/// to give the document as its host keys.
pub fn stof_open_keyring(keyring: &str, unlock: Vec<String>) -> Result<String, String> {
    let keys = crate::model::keyring::open_keyring(keyring, &unlock).map_err(|error| error.to_string())?;
    serde_json::to_string(&keys).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = stofGenerateKey)]
/// A new secret key (base64, 32 bytes from the system's secure random source).
pub fn stof_generate_key() -> String {
    crate::model::seal::generate_key()
}

#[wasm_bindgen(js_name = stofPublicKey)]
/// The public key (base64) for a secret key.
pub fn stof_public_key(secret_key: &str) -> Result<String, String> {
    crate::model::seal::public_key(secret_key).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = stofSign)]
/// Sign a message (a string's UTF-8 bytes, or bytes) under a context with a secret key: the signature (base64).
pub fn stof_sign(secret_key: &str, context: &str, message: JsValue) -> Result<String, String> {
    let bytes = message_bytes(&message)?;
    crate::model::seal::sign(secret_key, context, &bytes).map_err(|error| error.to_string())
}

#[wasm_bindgen(js_name = stofVerify)]
/// Is this a signature over this message (a string or bytes), under this context, by this public key?
pub fn stof_verify(public_key: &str, context: &str, message: JsValue, signature: &str) -> bool {
    match message_bytes(&message) {
        Ok(bytes) => crate::model::seal::verify(public_key, context, &bytes, signature),
        Err(_) => false,
    }
}

/// A message's bytes: a string's UTF-8, or a Uint8Array's bytes.
fn message_bytes(message: &JsValue) -> Result<Vec<u8>, String> {
    if let Some(text) = message.as_string() { return Ok(text.into_bytes()); }
    if message.is_instance_of::<js_sys::Uint8Array>() { return Ok(js_sys::Uint8Array::from(message.clone()).to_vec()); }
    Err("a message must be a string or a Uint8Array (the exact bytes that are signed)".into())
}

#[wasm_bindgen(js_name = stofEdit)]
/// Edit a Stof text in place, with edits as JSON text (see `parser::edit::edits_from_json`).
pub fn stof_edit(text: &str, edits: &str) -> Result<String, String> {
    crate::parser::edit::edit_json(text, edits).map_err(|error| error.to_string())
}


#[wasm_bindgen]
/// Server-sent events from a streamed body (doc.ts Http.next(resp, 'sse')): the same parser the native runtime uses,
/// so a stream reads the same in every host. Push the bytes as they arrive, then take whole events.
pub struct StofSse {
    state: SseState,
    buffer: bytes::BytesMut,
}
#[wasm_bindgen]
impl StofSse {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self { state: SseState::default(), buffer: bytes::BytesMut::new() }
    }

    /// Add bytes that arrived.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole event as a Map (event, data, id), or null. `ended`: no more bytes are coming.
    pub fn next(&mut self, ended: bool) -> JsValue {
        match self.state.next_event(&mut self.buffer, ended) {
            Some(event) => {
                let map = js_sys::Map::new();
                map.set(&"event".into(), &event.event.into());
                map.set(&"data".into(), &event.data.into());
                map.set(&"id".into(), &event.id.map(JsValue::from).unwrap_or(JsValue::NULL));
                map.into()
            },
            None => JsValue::NULL,
        }
    }
}


#[wasm_bindgen]
/// AWS event stream messages from a streamed body (http.ts Http.next(resp, 'aws'), Ex. Bedrock's): the same reader
/// the native runtime uses. Push the bytes as they arrive, then take whole messages.
pub struct StofAws {
    buffer: bytes::BytesMut,
}
#[wasm_bindgen]
impl StofAws {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self { buffer: bytes::BytesMut::new() }
    }

    /// Add bytes that arrived.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole message as a Map (event, type, data), or null. A message that can't be read throws.
    pub fn next(&mut self) -> Result<JsValue, JsError> {
        match crate::model::http::aws::next_aws_event(&mut self.buffer) {
            Some(Ok(event)) => {
                let map = js_sys::Map::new();
                map.set(&"event".into(), &event.event.into());
                map.set(&"type".into(), &event.kind.into());
                map.set(&"data".into(), &event.data.into());
                Ok(map.into())
            },
            Some(Err(error)) => Err(JsError::new(&error)),
            None => Ok(JsValue::NULL),
        }
    }
}

#[wasm_bindgen(js_name = awsSign)]
/// The headers that sign a request with AWS Signature Version 4 (http.ts, for Http's `sign`): the same signing the
/// native runtime does. `key` is the host's key, already in place of its placeholder; `amz_date` the time (Ex.
/// 20150830T123600Z). Gives a Map of header names to values.
pub fn aws_sign(method: &str, url: &str, body: &[u8], key: &str, region: &str, service: &str, amz_date: &str) -> Result<js_sys::Map, JsError> {
    use crate::model::http::sign::{aws_sigv4, AwsSign};
    let headers = aws_sigv4(method, url, body, &AwsSign { key, region, service }, amz_date).map_err(|error| JsError::new(&error))?;
    let map = js_sys::Map::new();
    for (name, value) in headers { map.set(&name.into(), &value.into()); }
    Ok(map)
}


#[wasm_bindgen]
/// Stof Document.
/// This is the entire interface for wasm/js (Runtime + Graph).
pub struct Stof {
    docid: String,
    graph: RefCell<Graph>,
    /// The calls running with an id, so exit(id) can stop one (outside the graph, which a running step borrows).
    calls: RefCell<FxHashMap<String, CallToken>>,
}
impl Drop for Stof {
    /// Freed (dispose(), or garbage collected): its JS library functions go too, instead of staying in the table of
    /// every document's functions for as long as the page or process runs.
    fn drop(&mut self) {
        StofFunc::forget(&self.docid);
    }
}

#[wasm_bindgen]
/// A call in progress (see `Stof::step`): the host runs it one step at a time, so a trap in the engine ends the
/// call with an error the host can catch.
pub struct StofTask {
    task: HostTask,
    /// Its id, when it was started with one (exit(id) stops it).
    id: Option<String>,
}

impl From<Graph> for Stof {
    fn from(graph: Graph) -> Self {
        Self {
            docid: crate::model::random_string(10),
            graph: RefCell::new(graph),
            calls: Default::default(),
        }
    }
}
/// While Stof runs a step, the document is borrowed. A library function can call back into it with the async methods
/// (`await doc.call(..)`): those run after the step, once the document is free. A synchronous method called during
/// the step (Ex. `doc.get` before the function's first await) finds it busy: this error, instead of crashing the engine.
const BUSY: &str = "the document is busy running a step: from a library function, call back with the async methods (await doc.call(..), doc.callSource(..)), or call synchronous ones (get, set, sync_call, ..) after an await";

impl Stof {
    #[inline]
    fn graph_mut(&self) -> Result<std::cell::RefMut<'_, Graph>, String> {
        self.graph.try_borrow_mut().map_err(|_| BUSY.to_string())
    }

    #[inline]
    fn graph_ref(&self) -> Result<std::cell::Ref<'_, Graph>, String> {
        self.graph.try_borrow().map_err(|_| BUSY.to_string())
    }

    /// A task, registered under its id (if any) with a token `exit` can stop it with, and given its own time limit (if
    /// any: undefined for the document's, null for none, or milliseconds).
    fn with_id(&self, mut task: HostTask, id: Option<String>, timeout: JsValue) -> Result<StofTask, String> {
        let token = if timeout.is_undefined() {
            CallToken::default()
        } else if timeout.is_null() {
            CallToken::with_limit(None)
        } else {
            match timeout.as_f64() {
                Some(ms) if ms >= 0. && ms.is_finite() => CallToken::with_limit(Some(std::time::Duration::from_secs_f64(ms / 1000.))),
                _ => return Err("timeout must be a number of milliseconds (0 or more), or null for no limit".into()),
            }
        };
        if id.is_some() || !timeout.is_undefined() { task.set_stop(token.clone()); }
        if let Some(id) = &id { self.calls.borrow_mut().insert(id.clone(), token); }
        Ok(StofTask { task, id })
    }

    /// A task is done: its id is free again.
    fn end_call(&self, task: &mut StofTask) {
        if let Some(id) = task.id.take() {
            self.calls.borrow_mut().remove(&id);
        }
    }
}
#[wasm_bindgen]
impl Stof {
    #[wasm_bindgen(constructor)]
    /// Construct a new document.
    pub fn new() -> Self {
        // a new document is an empty object, like `new({})`: host paths (get, set, call) start at its main root
        let mut graph = Graph::default();
        graph.ensure_main_root();
        Self {
            docid: crate::model::random_string(10),
            graph: RefCell::new(graph),
            calls: Default::default(),
        }
    }

    /// A copy of this document that's its own (see Graph::duplicate): the same objects and data, sealed the same, with
    /// the same limits and settings. Its JS library functions still point at this document's: the host adds its own.
    pub fn copy(&self) -> Result<Stof, String> {
        let graph = self.graph_ref()?.duplicate().map_err(|error| error.to_string())?;
        Ok(Stof::from(graph))
    }

    /// Get the ID of this document as a string.
    pub fn docid(&self) -> String {
        self.docid.clone()
    }
    
    /// Get a value from this graph using the Stof runtime (all language features supported).
    pub fn get(&self, path: &str, start: JsValue) -> Result<JsValue, String> {
        let mut proc_env = ProcEnv::default();
        let mut graph = self.graph_mut()?;
        // always a main root to start from (an empty document, or one whose root was removed): never a missing self
        let main = graph.ensure_main_root();
        proc_env.self_stack.push(main);
        match to_graph_value(start, &graph) {
            Val::Obj(start) => {
                proc_env.self_stack.push(start);
            },
            _ => {}
        }
        let path = graph.host_path(path, proc_env.self_stack.last());
        let instruction: Arc<dyn Instruction> = Arc::new(Base::LoadVariable(path.into(), false, false));

        let _ = instruction.exec(&mut proc_env, &mut *graph); // don't care about res
        
        if let Some(var) = proc_env.stack.pop() {
            Ok(JsValue::from(var.get()))
        } else {
            Ok(JsValue::NULL)
        }
    }

    /// Set a value onto this graph using the Stof runtime.
    pub fn set(&self, path: &str, value: JsValue, start: JsValue) -> Result<bool, String> {
        let mut proc_env = ProcEnv::default();
        let mut graph = self.graph_mut()?;
        // always a main root to start from (an empty document, or one whose root was removed): never a missing self
        let main = graph.ensure_main_root();
        proc_env.self_stack.push(main);
        match to_graph_value(start, &graph) {
            Val::Obj(start) => {
                proc_env.self_stack.push(start);
            },
            _ => {}
        }
        proc_env.stack.push(Variable::val(to_graph_value(value, &graph)));
        let path = graph.host_path(path, proc_env.self_stack.last());
        let instruction: Arc<dyn Instruction> = Arc::new(Base::SetVariable(path.into()));
        match instruction.exec(&mut proc_env, &mut *graph) {
            Ok(_res) => Ok(true),
            Err(_err) => Ok(false)
        }
    }


    /*****************************************************************************
     * Runtime.
     *****************************************************************************/
    
    /// Start running functions with the given attribute(s) in this document (#[main] by default), as a task the
    /// host runs with `step` and then `report` (doc.ts `run`).
    pub fn start_run(&self, attributes: JsValue) -> Result<StofTask, String> {
        let mut attrs = FxHashSet::default();
        {
            let graph = self.graph_ref()?;
            match to_graph_value(attributes, &graph) {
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
        }
        let mut graph = self.graph_mut()?;
        Ok(StofTask { task: HostTask::run(&mut *graph, &Some(attrs), true), id: None })
    }

    /// Synchronous run functions with the given attribute(s) in this document.
    /// Attributes defaults to #[main] functions if null or undefined.
    /// Async TS lib functions will not work with this, but it will be faster.
    pub fn sync_run(&self, attributes: JsValue) -> Result<String, String> {
        let mut attrs = FxHashSet::default();
        let mut graph = self.graph_mut()?;
        match to_graph_value(attributes, &graph) {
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
        Runtime::run_attribute_functions(&mut *graph, None, &Some(attrs), true)
    }

    /// Start a call to a function in the document (by path), as a task the host runs with `step` and then
    /// `result` (doc.ts `call`). Pass an array of arguments, or undefined for none.
    /// With an id (doc.ts `procCall`), `exit(id)` stops it. A timeout is the call's own time limit in place of the
    /// document's (setMaxExecutionTime): undefined for the document's, null for none, or milliseconds.
    pub fn start_call(&self, path: &str, args: JsValue, id: Option<String>, timeout: JsValue) -> Result<StofTask, String> {
        let mut graph = self.graph_mut()?;
        let arguments = call_arguments(args, &graph);
        let task = HostTask::call(&mut *graph, path, arguments);
        drop(graph);
        self.with_id(task, id, timeout)
    }

    /// Synchronous call a singular function in the document (by path).
    /// If no arguments, pass undefined as args.
    /// Otherwise, pass an array of arguments as args.
    /// Async TS lib functions will not work with this, but it will be faster.
    pub fn sync_call(&self, path: &str, args: JsValue) -> Result<JsValue, JsValue> {
        let mut arguments = vec![];
        let mut graph = self.graph_mut()?;
        match to_graph_value(args, &graph) {
            Val::List(vals) => {
                for val in *vals {
                    arguments.push(val.read().clone());
                }
            },
            Val::Void => { /* Undefined value. */ },
            val => {
                arguments.push(val);
            }
        }
        match Runtime::call(&mut *graph, path, arguments) {
            Ok(res) => Ok(JsValue::from(res)),
            Err(err) => Err(call_error(&err))
        }
    }


    /// Start a call to a function from Stof source without adding it to the document, as a task the host runs
    /// with `step` and then `result` (doc.ts `callSource`). The source's first function runs with self as the node
    /// (an object path or ID, the root by default), and everything the source declares is removed after the call.
    pub fn start_call_source(&self, src: &str, args: JsValue, node: JsValue) -> Result<StofTask, String> {
        let mut graph = self.graph_mut()?;
        let arguments = call_arguments(args, &graph);
        let context = context_node(node, &graph)?;
        HostTask::call_source(&mut *graph, src, context, arguments)
            .map(|task| StofTask { task, id: None })
            .map_err(|err| err.to_string())
    }

    /// Stop a running call by the id it was started with: its processes end at their next step (the streams it
    /// opened close), and its result is undefined. Returns whether a call with that id was running.
    pub fn exit(&self, id: &str) -> bool {
        self.calls.borrow().get(id).is_some_and(|token| { token.stop(); true })
    }

    /// Run one step of a task: 0 when it's finished, 1 for more, 2 for more after yielding to the event loop.
    /// A document that's busy (another step holds it) ends the task with that error (returns 0).
    pub fn step(&self, task: &mut StofTask) -> u8 {
        match self.graph.try_borrow_mut() {
            Ok(mut graph) => task.task.step(&mut *graph),
            Err(_) => {
                task.task.fail("the document is busy: another call holds it while the call gate is acquired".into());
                0
            },
        }
    }

    /// Whether a task is only waiting (its processes are asleep: Ex. on the network, a timer, or a host promise), so the
    /// host can let other calls on the document run until it wakes.
    pub fn idle(&self, task: &StofTask) -> bool {
        task.task.idle()
    }

    /// What an idle task waits on, so the host can sleep until it wakes: `{ ids, wakeIn, ready }`, the IDs of the wake
    /// references it sleeps on (its wake listener is told when one is set), the ms until its soonest wake time (null
    /// without one), and whether one is already awake (step it now).
    pub fn waits(&self, task: &StofTask) -> JsValue {
        let waits = task.task.waits();
        let out = js_sys::Object::new();
        let ids = js_sys::Array::new();
        for id in &waits.ids { ids.push(&JsValue::from_f64(*id as f64)); }
        let wake_in = waits.wake_in.map_or(JsValue::NULL, |left| JsValue::from_f64(left.as_secs_f64() * 1000.));
        let _ = js_sys::Reflect::set(&out, &"ids".into(), &ids);
        let _ = js_sys::Reflect::set(&out, &"wakeIn".into(), &wake_in);
        let _ = js_sys::Reflect::set(&out, &"ready".into(), &JsValue::from_bool(waits.ready));
        out.into()
    }

    /// End a task with this error (Ex. the host's call gate failed): `result` or `report` returns it.
    pub fn fail(&self, task: &mut StofTask, message: String) {
        task.task.fail(message);
    }

    /// A finished call's result (`start_call`, `start_call_source`).
    pub fn result(&self, task: &mut StofTask) -> Result<JsValue, JsValue> {
        self.end_call(task);
        let mut graph = self.graph_mut()?;
        match task.task.result(&mut *graph) {
            Ok(res) => Ok(JsValue::from(res)),
            Err(err) => Err(call_error(&err)),
        }
    }

    /// A finished run's report (`start_run`).
    pub fn report(&self, task: &mut StofTask) -> Result<String, String> {
        self.end_call(task);
        let graph = self.graph_ref()?;
        task.task.report(&graph)
    }

    /// Synchronous call a function from Stof source without adding it to the document.
    /// Async TS lib functions will not work with this, but it will be faster.
    pub fn sync_call_source(&self, src: &str, args: JsValue, node: JsValue) -> Result<JsValue, JsValue> {
        let mut graph = self.graph_mut()?;
        let arguments = call_arguments(args, &graph);
        let context = context_node(node, &graph)?;
        match Runtime::call_source(&mut *graph, src, context, arguments) {
            Ok(res) => Ok(JsValue::from(res)),
            Err(err) => Err(call_error(&err))
        }
    }

    /// Remove a field, function, or object by path (Ex. "config.staging"), like drop() in Stof.
    /// A field that holds an object drops the object too, unless shallow (then only the field is removed).
    /// Returns whether anything was removed.
    pub fn remove(&self, path: &str, shallow: bool) -> Result<bool, String> {
        Ok(self.graph_mut()?.remove(path, shallow))
    }


    /*****************************************************************************
     * Interop.
     *****************************************************************************/
    
    /// Insert a JS function as a library function, available in Stof.
    pub fn js_library_function(&self, func: StofFunc) -> Result<(), String> {
        let mut graph = self.graph_mut()?;
        graph.insert_libfunc(func.get_func());
        Ok(())
    }

    #[wasm_bindgen(js_name = allowHttp)]
    /// Give this document network access (the Http library, using fetch). Off by default.
    pub fn allow_http(&self) -> Result<(), String> {
        self.graph_mut()?.allow_http();
        Ok(())
    }

    #[wasm_bindgen(js_name = allowHtmlTags)]
    /// Elements the html format may write (Ex. the components your page renders): only these, instead of the
    /// standard HTML elements and custom elements. Documents can't change it. Calling it again adds elements.
    pub fn allow_html_tags(&self, tags: Vec<String>) -> Result<(), String> {
        self.graph_mut()?.allow_html_tags(tags);
        Ok(())
    }

    /// Seal an object (path, or a type as "<Name>") and everything under it: its functions can be called but not
    /// changed (see `model::seal`). With `fields`, its fields are frozen too. With `expected`, only if its digest is
    /// that. With `public_key` and `signature`, only if the digest is signed by that key. Returns the digest.
    /// With `removable`, it can still be removed whole. With `reads` (paths, looked up each time the part is entered),
    /// its code reaches only itself and those objects; with `hosts`, its Http.fetch reaches only those hosts; with
    /// `libs`, it calls only those libraries (host libraries included); with `time` (ms), it runs for at most that
    /// long each time it's entered; with `calls` (function paths), those functions are its gates: it may call them,
    /// and they run unconfined (see `model::seal::Confine`); with `writes` (paths), it may change those objects too;
    /// with `memory` (bytes), what it holds from call to call and uses while it runs stays under that.
    pub fn seal(&self, path: &str, fields: Option<bool>, expected: Option<String>, public_key: Option<String>, signature: Option<String>, removable: Option<bool>, reads: Option<Vec<String>>, hosts: Option<Vec<String>>, libs: Option<Vec<String>>, time: Option<f64>, calls: Option<Vec<String>>, writes: Option<Vec<String>>, memory: Option<f64>) -> Result<String, String> {
        let mut graph = self.graph_mut()?;
        let calls = match calls {
            Some(paths) => Some(graph.seal_calls(&paths).map_err(|error| error.to_string())?),
            None => None,
        };
        let time = match time {
            Some(ms) if !(ms > 0.0) || !ms.is_finite() => return Err("sealed: seal time must be more than 0 ms".into()),
            Some(ms) => Some(web_time::Duration::from_micros((ms * 1000.0) as u64)),
            None => None,
        };
        let memory = memory.map(crate::model::seal::seal_memory).transpose().map_err(|error| error.to_string())?;
        let options = SealOptions { fields: fields.unwrap_or(false), removable: removable.unwrap_or(false), reads, writes, hosts, libs, time, memory, calls };
        let res = match (public_key, signature) {
            (Some(key), Some(signature)) => {
                if let Some(expected) = &expected {
                    let digest = graph.digest_path(path, options.fields).map_err(|e| e.to_string())?;
                    if !digest.eq_ignore_ascii_case(expected.trim()) {
                        return Err(format!("sealed: {path} isn't what was expected: its digest is {digest}, not {expected}"));
                    }
                }
                graph.seal_signed_with(path, &options, &key, &signature)
            },
            (None, None) => graph.seal_path_with(path, &options, expected.as_deref()),
            _ => return Err("a signature needs both a public key and a signature".into()),
        };
        res.map_err(|error| error.to_string())
    }

    /// How an object (a path, or a type as "<Name>") is sealed, as JSON: { part, fields, removable, confined:
    /// [{ reads, writes, hosts, libs, time, memory, calls }] }, or null when it isn't sealed.
    pub fn sealed(&self, path: &str) -> Result<Option<String>, String> {
        let graph = self.graph_ref()?;
        let info = graph.seal_info_path(path).map_err(|error| error.to_string())?;
        Ok(info.map(|info| info.to_json(&graph).to_string()))
    }

    /// Unseal an object that `seal` sealed (path, or a type as "<Name>").
    pub fn unseal(&self, path: &str) -> Result<(), String> {
        self.graph_mut()?.unseal_path(path).map_err(|error| error.to_string())
    }

    /// The seal digest of an object (path, or a type as "<Name>"), with its fields' values when `fields`.
    pub fn digest(&self, path: &str, fields: Option<bool>) -> Result<String, String> {
        self.graph_ref()?.digest_path(path, fields.unwrap_or(false)).map_err(|error| error.to_string())
    }

    #[wasm_bindgen(js_name = allowHtmlAttributes)]
    /// Attributes the html format writes only when allowed: `style`, `action`, and `formaction` (off by default).
    /// Documents can't change it. Calling it again adds attributes.
    pub fn allow_html_attributes(&self, attributes: Vec<String>) -> Result<(), String> {
        self.graph_mut()?.allow_html_attributes(attributes);
        Ok(())
    }

    #[wasm_bindgen(js_name = keepSource)]
    /// Keep each function's source text from now on (off by default), so the readable `stof` export writes
    /// functions as Stof. It costs the memory of the text.
    pub fn keep_source(&self, keep: Option<bool>) -> Result<(), String> {
        self.graph_mut()?.keep_source(keep.unwrap_or(true));
        Ok(())
    }

    /// Print nothing to the console (off by default): no parse warnings, test progress, or pln/err/dbg output.
    /// Results and errors still come back (Ex. `test` still returns its report).
    pub fn quiet(&self, quiet: Option<bool>) -> Result<(), String> {
        self.graph_mut()?.quiet(quiet.unwrap_or(true));
        Ok(())
    }

    #[wasm_bindgen(js_name = setMaxExecutionTime)]
    /// How long a call can run, in milliseconds, before it fails with an execution timeout (null for no limit).
    /// Defaults to 120,000 (2 minutes).
    pub fn set_max_execution_time(&self, ms: Option<f64>) -> Result<(), String> {
        self.graph_mut()?.max_execution_time = ms.map(|ms| std::time::Duration::from_millis(ms.max(0.) as u64));
        Ok(())
    }

    #[wasm_bindgen(js_name = setMaxMemory)]
    /// How much memory a call can use, in bytes, before it fails with a memory limit error (null for no limit).
    /// Defaults to 268,435,456 (256 MB).
    pub fn set_max_memory(&self, bytes: Option<f64>) -> Result<(), String> {
        self.graph_mut()?.max_memory = bytes.map(|bytes| bytes.max(0.) as usize);
        Ok(())
    }


    /*****************************************************************************
     * I/O
     *****************************************************************************/
    
    /// Parse Stof into this document, optionally within the specified node (pass null for root node).
    pub fn parse(&self, stof: &str, node: JsValue, profile: &str) -> Result<bool, String> {
        self.string_import(stof, "stof", node, profile)
    }

    #[wasm_bindgen(js_name = objImport)]
    /// Import a JS object value.
    pub fn js_obj_import(&self, js_obj: JsValue, node: JsValue) -> Result<bool, String> {
        if let Ok(value) = serde_wasm_bindgen::from_value::<serde_json::Value>(js_obj) {
            let mut graph = self.graph_mut()?;
            let val = to_graph_value(node, &graph);
            let mut parse_node = graph.ensure_main_root();
            match val {
                Val::Obj(node) => {
                    if node.node_exists(&graph) {
                        parse_node = node;
                    } else {
                        return Ok(false);
                    }
                },
                Val::Null |
                Val::Void => {},
                _ => {
                    return Ok(false);
                }
            }
            parse_json_object_value(&mut *graph, &parse_node, value);
            return Ok(true);
        }
        Err(format!("failed to import js object"))
    }

    #[wasm_bindgen(js_name = stringImport)]
    /// String import, using a format of choice (including stof).
    pub fn string_import(&self, src: &str, format: &str, node: JsValue, profile: &str) -> Result<bool, String> {
        let mut graph = self.graph_mut()?;
        let val = to_graph_value(node, &graph);
        let mut parse_node = graph.ensure_main_root();
        match val {
            Val::Obj(node) => {
                if node.node_exists(&graph) {
                    parse_node = node;
                } else {
                    return Ok(false);
                }
            },
            Val::Null |
            Val::Void => {},
            Val::Str(path) => {
                // a path to an object (Ex. 'plugins.weather'): an error when there's none, never a quiet no-op
                match graph.host_object(&path) {
                    Some(node) => parse_node = node,
                    None => return Err(format!("there's no object at '{path}' to parse into")),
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

        match graph.string_import(format, src, Some(parse_node), &profile) {
            Ok(_) => Ok(true),
            Err(err) => Err(err.to_string())
        }
    }
    
    #[wasm_bindgen(js_name = binaryImport)]
    /// Binary import (Uint8Array), using a format of choice.
    /// Format can also be a content type (for HTTP-like situations).
    pub fn binary_import(&self, bytes: JsValue, format: &str, node: JsValue, profile: &str) -> Result<bool, String> {
        let mut graph = self.graph_mut()?;
        let val = to_graph_value(node, &graph);
        let mut parse_node = graph.ensure_main_root();
        match val {
            Val::Obj(node) => {
                if node.node_exists(&graph) {
                    parse_node = node;
                } else {
                    return Ok(false);
                }
            },
            Val::Null |
            Val::Void => {},
            Val::Str(path) => {
                // a path to an object (Ex. 'plugins.weather'): an error when there's none, never a quiet no-op
                match graph.host_object(&path) {
                    Some(node) => parse_node = node,
                    None => return Err(format!("there's no object at '{path}' to parse into")),
                }
            },
            _ => {
                return Ok(false);
            }
        }
        let array = Uint8Array::from(bytes);
        let bytes = Bytes::from(array.to_vec());
        let profile = match profile {
            "prod" => Profile::prod(),
            "test" => Profile::test(),
            "prod_docs" => Profile::docs(false),
            "untrusted" => Profile::untrusted(),
            "docs" => Profile::docs(true),
            _ => Profile::default(),
        };
        match graph.binary_import(format, bytes, Some(parse_node), &profile) {
            Ok(_) => Ok(true),
            Err(err) => Err(err.to_string())
        }
    }

    #[wasm_bindgen(js_name = registerPackage)]
    /// Give this document a package without a file (Graph::register_package): `import '@name'` parses these bytes
    /// (bstf) when there's no file for it. The SDK's doc.ai() registers the AI package this way.
    pub fn register_package(&self, name: &str, bytes: JsValue) -> Result<(), String> {
        let mut graph = self.graph_mut()?;
        graph.register_package(name, Bytes::from(Uint8Array::from(bytes).to_vec()));
        Ok(())
    }

    #[wasm_bindgen(js_name = stringExport)]
    /// String export, using a format of choice.
    pub fn string_export(&self, format: &str, node: JsValue) -> Result<String, String> {
        let graph = self.graph_ref()?;
        let val = to_graph_value(node, &graph);
        let exp_node;
        match val {
            Val::Obj(node) => {
                if node.node_exists(&graph) {
                    exp_node = node;
                } else {
                    return Err(format!("export node not found"));
                }
            },
            Val::Null |
            Val::Void => {
                if let Some(root) = graph.main_root() {
                    exp_node = root;
                } else {
                    return Err(format!("export node not found"));
                }
            },
            // a path, like get, set, and call take (Ex. "config.production")
            Val::Str(path) => {
                match graph.host_node(&path) {
                    Some(node) => exp_node = node,
                    None => return Err(format!("export node not found")),
                }
            },
            _ => {
                return Err(format!("export node not found"));
            }
        }
        drop(graph);
        // computed values (Ex. #[attr] functions in html) are called first, when the document isn't busy
        let res = match self.graph.try_borrow_mut() {
            Ok(mut graph) => graph.stringify(format, Some(exp_node)),
            Err(_) => self.graph_ref()?.string_export(format, Some(exp_node)),
        };
        match res {
            Ok(val) => Ok(val),
            Err(err) => Err(err.to_string())
        }
    }

    #[wasm_bindgen(js_name = binaryExport)]
    /// Binary export (Uint8Array), using a format of choice.
    /// Format can also be a content type (for HTTP-like situations).
    pub fn binary_export(&self, format: &str, node: JsValue) -> Result<JsValue, String> {
        let graph = self.graph_ref()?;
        let val = to_graph_value(node, &graph);
        let exp_node;
        match val {
            Val::Obj(node) => {
                if node.node_exists(&graph) {
                    exp_node = node;
                } else {
                    return Err(format!("export node not found"));
                }
            },
            Val::Null |
            Val::Void => {
                if let Some(root) = graph.main_root() {
                    exp_node = root;
                } else {
                    return Err(format!("export node not found"));
                }
            },
            // a path, like get, set, and call take (Ex. "config.production")
            Val::Str(path) => {
                match graph.host_node(&path) {
                    Some(node) => exp_node = node,
                    None => return Err(format!("export node not found")),
                }
            },
            _ => {
                return Err(format!("export node not found"));
            }
        }
        drop(graph);
        // computed values (Ex. #[attr] functions in html) are called first, when the document isn't busy
        let res = match self.graph.try_borrow_mut() {
            Ok(mut graph) => graph.blobify(format, Some(exp_node)),
            Err(_) => self.graph_ref()?.binary_export(format, Some(exp_node)),
        };
        match res {
            Ok(bytes) => Ok(JsValue::from(Uint8Array::from(bytes.as_ref()))),
            Err(err) => Err(err.to_string())
        }
    }
}


/// Call arguments from JS: an array of arguments, a single value, or undefined for none.
fn call_arguments(args: JsValue, graph: &Graph) -> Vec<Val> {
    match to_graph_value(args, graph) {
        Val::List(vals) => vals.into_iter().map(|val| val.read().clone()).collect(),
        Val::Void => vec![],
        val => vec![val],
    }
}

/// The object a call runs on: an object path or ID, or null/undefined for the main root.
fn context_node(node: JsValue, graph: &Graph) -> Result<Option<NodeRef>, String> {
    match to_graph_value(node, graph) {
        Val::Null | Val::Void => Ok(None),
        Val::Obj(node) if node.node_exists(graph) => Ok(Some(node)),
        Val::Str(path) => match graph.host_node(&path) {
            Some(node) => Ok(Some(node)),
            None => Err(format!("object '{path}' not found")),
        },
        _ => Err(format!("node must be an object path or ID")),
    }
}
