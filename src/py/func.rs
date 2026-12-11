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

use std::{cell::{Cell, RefCell}, sync::{Arc, Mutex, Weak}};
use pyo3::{Py, PyAny, PyErr, Python, exceptions::PyValueError, types::PyTuple};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, LibFunc, stof_std::THROW}, py::value::{py_any_to_val, val_to_py}, runtime::{Val, Variable, WakeRef, instruction::{Instruction, Instructions}, instructions::Base, proc::ProcEnv, wake}};


/// Where an async library function's Python call leaves its result (see `HostCall`).
type HostResult = Arc<Mutex<Option<Result<Py<PyAny>, PyErr>>>>;

/// An async library function's Python call, waiting to run with the document let go (see `run_host_calls`).
struct HostCall {
    func: Arc<Py<PyAny>>,
    args: Py<PyTuple>,
    result: HostResult,
    wake: WakeRef,
}

thread_local! {
    /// How many calls this thread is driving (Doc's `drive`): an async library function waits for its driver only
    /// when there is one.
    static DRIVING: Cell<u32> = const { Cell::new(0) };
    /// The async library functions' Python calls this thread's driver runs next, with the document let go.
    static HOST_CALLS: RefCell<Vec<HostCall>> = const { RefCell::new(Vec::new()) };
}

/// While it lives, this thread is driving a call (see `DRIVING`).
pub struct Driving;
impl Driving {
    pub fn start() -> Self {
        DRIVING.with(|driving| driving.set(driving.get() + 1));
        Self
    }
}
impl Drop for Driving {
    fn drop(&mut self) {
        DRIVING.with(|driving| driving.set(driving.get().saturating_sub(1)));
    }
}

/// Whether this thread has async library functions' Python calls to run.
pub fn has_host_calls() -> bool {
    HOST_CALLS.with(|calls| !calls.borrow().is_empty())
}

/// Run the async library functions' Python calls waiting on this thread, with the GIL, while the driver has let go of
/// the document (so a function can call back into it), leaving each result for its process and waking it.
pub fn run_host_calls() {
    loop {
        let next = HOST_CALLS.with(|calls| {
            let mut calls = calls.borrow_mut();
            if calls.is_empty() { None } else { Some(calls.remove(0)) }
        });
        let Some(call) = next else { break };
        let result = Python::attach(|py| call.func.call1(py, call.args.bind(py).clone()));
        if let Ok(mut slot) = call.result.lock() { *slot = Some(result); }
        wake(&call.wake);
    }
}


/// A document's Python library functions, by (library, name): the only strong references to them.
pub type PyFuncs = FxHashMap<(String, String), Arc<Py<PyAny>>>;

/// Create and insert a python function as a Stof library function.
///
/// Each document keeps its own functions (two documents can both register `App.handler`), and any thread can call
/// the document. The document holds the callable in `funcs` (which Python's garbage collector can see: Doc's
/// __traverse__), and its library table only a weak reference. So a function that refers back to its document
/// (Ex. a lambda that calls doc.get) doesn't keep the document alive forever: the cycle is collected like any other.
pub fn set_py_lib_func(graph: &mut Graph, funcs: &mut PyFuncs, lib: &str, name: &str, func: Py<PyAny>, is_async: bool) {
    let callable = Arc::new(func);
    let weak = Arc::downgrade(&callable);
    funcs.insert((lib.to_string(), name.to_string()), callable);
    let clib = lib.to_string();
    let nm = name.to_string();
    let func = LibFunc {
        library: lib.into(),
        name: name.into(),
        is_async,
        docs: String::default(),
        params: crate::params![],
        unbounded_args: true,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(PyLibFuncIns::Call { arg_count, library: clib.clone(), name: nm.clone(), func: Some(weak.clone()), lets_go: is_async }));
            Ok(instructions)
        }),
    };
    graph.insert_libfunc(func);
}


#[derive(Debug, Clone, Serialize, Deserialize)]
enum PyLibFuncIns {
    Call {
        arg_count: usize,
        library: String,
        name: String,
        /// The Python callable, held by the document (runtime only: a Python function can't be serialized).
        #[serde(skip)]
        func: Option<Weak<Py<PyAny>>>,
        /// An async function: when a call is being driven, its Python call runs with the document let go, so it can
        /// call back into the document (Ex. a tool that reads the policy that's running it).
        #[serde(default)]
        lets_go: bool,
    },
    /// After an async function's Python call: its result (or its error, thrown).
    Resume {
        #[serde(skip)]
        result: Option<HostResult>,
    },
}
#[typetag::serde(name = "PyLibFuncIns")]
impl Instruction for PyLibFuncIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, crate::runtime::Error> {
        match self {
            Self::Call { arg_count, library, name, func, lets_go } => {
                if *lets_go && DRIVING.with(|driving| driving.get() > 0) {
                    // queue the Python call for the driver (it runs once this call only waits, with the document let
                    // go), and sleep until it's done
                    let queued = Python::attach(|py| {
                        let Some(py_func) = func.as_ref().and_then(|func| func.upgrade()) else {
                            return Err(PyValueError::new_err(format!("Python/Stof Function not found: {library}.{name}")));
                        };
                        if env.stack.len() < *arg_count {
                            return Err(PyValueError::new_err(format!("{library}.{name}: expected {arg_count} arguments on the stack")));
                        }
                        let args = env.stack.split_off(env.stack.len() - *arg_count);
                        let args: Vec<_> = args.into_iter().map(|arg| val_to_py(py, arg.get())).collect();
                        let args = PyTuple::new(py, args)?.unbind();
                        let result: HostResult = Arc::new(Mutex::new(None));
                        let wake_ref = WakeRef::default();
                        HOST_CALLS.with(|calls| calls.borrow_mut().push(HostCall { func: py_func, args, result: result.clone(), wake: wake_ref.clone() }));
                        Ok((result, wake_ref))
                    });
                    let mut instructions = Instructions::default();
                    match queued {
                        Ok((result, wake_ref)) => {
                            instructions.push(Arc::new(Base::CtrlSleepRef(wake_ref)));
                            instructions.push(Arc::new(PyLibFuncIns::Resume { result: Some(result) }));
                        },
                        Err(error) => {
                            instructions.push(Arc::new(Base::Literal(Val::Str(error.to_string().into()))));
                            instructions.push(THROW.clone());
                        },
                    }
                    return Ok(Some(instructions));
                }
                let res = Python::attach(|py| {
                    let Some(py_func) = func.as_ref().and_then(|func| func.upgrade()) else {
                        return Err(PyValueError::new_err(format!("Python/Stof Function not found: {library}.{name}")));
                    };
                    // the arguments are on the stack in order (the last one on top): any count
                    if env.stack.len() < *arg_count {
                        return Err(PyValueError::new_err(format!("{library}.{name}: expected {arg_count} arguments on the stack")));
                    }
                    let args = env.stack.split_off(env.stack.len() - *arg_count);
                    let args: Vec<_> = args.into_iter().map(|arg| val_to_py(py, arg.get())).collect();
                    match PyTuple::new(py, args) {
                        Ok(args) => py_func.call1(py, args),
                        Err(error) => Err(error),
                    }
                });
                match res {
                    Ok(result) => {
                        let val = Python::attach(|py| {
                            py_any_to_val(result.bind(py), &graph)
                        });
                        env.stack.push(Variable::val(val));
                        Ok(None)
                    },
                    Err(error) => {
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(Base::Literal(Val::Str(error.to_string().into()))));
                        instructions.push(THROW.clone());
                        return Ok(Some(instructions));
                    }
                }
            },
            Self::Resume { result } => {
                let taken = result.as_ref().and_then(|result| result.lock().ok().and_then(|mut slot| slot.take()));
                match taken {
                    Some(Ok(value)) => {
                        let val = Python::attach(|py| py_any_to_val(value.bind(py), &graph));
                        env.stack.push(Variable::val(val));
                        Ok(None)
                    },
                    Some(Err(error)) => {
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(Base::Literal(Val::Str(error.to_string().into()))));
                        instructions.push(THROW.clone());
                        Ok(Some(instructions))
                    },
                    None => {
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(Base::Literal(Val::Str("an async library function's call never finished".into()))));
                        instructions.push(THROW.clone());
                        Ok(Some(instructions))
                    },
                }
            },
        }
    }
}
