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

//! Std.intent: run an intent, a function declared by what it should do (`intent fn name(..) -> T { 'what it does' }`),
//! with the document's intent executor.
//!
//! Stof only finds the executor and hands it the intent: the function, its text (worked out on this call), and its
//! arguments. What an intent does is up to the executor: any object with `fn intent(func: fn, text: str, args: list)`
//! (Ex. the AI package's `Ai`, which has a model write the function, or a test double). An intent's `#[ai(obj)]`
//! names its executor; otherwise it's the one object declared with `#[intents]`. With no executor, an intent gives
//! null (and Stof warns once).

use std::sync::Arc;
use arcstr::{literal, ArcStr};
use imbl::vector;
use serde::{Deserialize, Serialize};
use crate::{model::{stof_std::STD_LIB, DataRef, Field, Func, Graph, LibFunc, Param}, runtime::{instruction::{Instruction, Instructions}, instructions::{call::FuncCall, Base}, proc::ProcEnv, Error, Type, Val, Variable}};


/// The attribute that declares a document's intent executor (on the field holding it).
pub const INTENTS_ATTR: ArcStr = literal!("intents");

/// The attribute an intent function has (`intent fn` adds it).
pub const INTENT_FUNC_ATTR: ArcStr = literal!("intent");

/// The attribute that names an intent's own executor.
pub const INTENT_AI_ATTR: ArcStr = literal!("ai");


/// Std.intent(func, text, args) -> unknown
pub fn std_intent() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "intent".into(),
        is_async: false,
        docs: r#"# Std::intent(func: fn, text: str, args: list = []) -> unknown
Run an intent with the document's intent executor: a function declared by what it should do (`intent fn`), its text (what it should do, worked out on this call), and its arguments. Returns what the executor gives (await it: an executor is usually async).

`intent fn name(..) -> T { expr }` has this body: `await intent(this, expr, [its arguments])`. Write it out when you want to do something around the call.

The executor is the intent's `#[ai(obj)]`, or else the one object declared with `#[intents]` (more than one is an error). An executor is any object with `fn intent(func: fn, text: str, args: list) -> unknown` (Ex. the AI package's `Ai`). With no executor, an intent gives null, and Stof warns once.
```rust
#[intents]
echo: {
    fn intent(func: fn, text: str, args: list) -> str { `${func.name()}: ${text}` }
}

intent fn greet(name: str) -> str { `a greeting for ${name}` }

fn check() {
    assert_eq(self.greet('Ada'), 'greet: a greeting for Ada');
}
```"#.into(),
        params: crate::params![
            Param { name: "func".into(), param_type: Type::Fn, default: None },
            Param { name: "text".into(), param_type: Type::Str, default: None },
            Param { name: "args".into(), param_type: Type::List, default: Some(Arc::new(Base::Literal(Val::List(Default::default())))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(IntentIns {}));
            Ok(instructions)
        })
    }
}


/// Std.intent_executor(func) -> obj
pub fn std_intent_executor() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "intent_executor".into(),
        is_async: false,
        docs: r#"# Std::intent_executor(func: fn) -> obj
The executor an intent runs with: its `#[ai(obj)]`, or else the document's `#[intents]` object, or null when there's neither (see `Std::intent`). An executor uses it to find the intents it runs (Ex. to write them all ahead of time).
```rust
assert_eq(intent_executor(self.greet), self.echo);
```"#.into(),
        params: crate::params![
            Param { name: "func".into(), param_type: Type::Fn, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(IntentExecutorIns {}));
            Ok(instructions)
        })
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Push an intent's executor (or null).
pub struct IntentExecutorIns {}
#[typetag::serde(name = "IntentExecutorIns")]
impl Instruction for IntentExecutorIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let Some(dref) = env.stack.pop().and_then(|var| var.try_func()) else {
            return Err(Error::Custom(literal!("Std::intent_executor needs an intent's function")));
        };
        let executor = intent_executor(graph, &dref)?.unwrap_or_else(|| Variable::val(Val::Null));
        env.stack.push(executor);
        Ok(None)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Find the intent's executor, and call its `intent` (or give null when there's none).
pub struct IntentIns {}
#[typetag::serde(name = "IntentIns")]
impl Instruction for IntentIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let args = env.stack.pop().unwrap_or_else(|| Variable::val(Val::List(Default::default())));
        let text = env.stack.pop().unwrap_or_else(|| Variable::val(Val::Null));
        let Some(func) = env.stack.pop() else { return Err(Error::Custom(literal!("Std::intent needs the intent's function"))) };
        let Some(dref) = func.try_func() else { return Err(Error::Custom(literal!("Std::intent needs the intent's function (this, in its body)"))) };

        let Some(executor) = intent_executor(graph, &dref)? else {
            if !graph.intent_unexecuted {
                graph.intent_unexecuted = true;
                #[cfg(not(target_arch = "wasm32"))]
                if !graph.quiet {
                    let name = dref.data_name(graph).map(|name| name.to_string()).unwrap_or_default();
                    eprintln!("warning: the intent {name} ran with no executor, so it gave null (declare one with #[intents], or give the intent #[ai(obj)])");
                }
            }
            env.stack.push(Variable::val(Val::Null));
            return Ok(None);
        };

        let mut instructions = Instructions::default();
        instructions.push(Arc::new(Base::Variable(executor)));
        instructions.push(Arc::new(FuncCall {
            func: None,
            search: Some("intent".into()),
            stack: true,
            as_ref: false,
            cnull: false,
            args: vector![
                Arc::new(Base::Variable(func)) as Arc<dyn Instruction>,
                Arc::new(Base::Variable(text)),
                Arc::new(Base::Variable(args)),
            ],
            oself: None,
            site: Default::default(),
        }));
        Ok(Some(instructions))
    }
}


/// An intent's executor: its #[ai(obj)], or the document's #[intents] object (None when there's neither).
pub fn intent_executor(graph: &mut Graph, func: &DataRef) -> Result<Option<Variable>, Error> {
    if let Some(func) = graph.get_stof_data::<Func>(func) {
        match func.attributes.get(INTENT_AI_ATTR.as_str()) {
            Some(Val::Obj(obj)) => return Ok(Some(Variable::val(Val::Obj(obj.clone())))),
            Some(Val::Null) | None => {},
            Some(_) => return Err(Error::Custom(literal!("an intent's #[ai(..)] names an object: its executor"))),
        }
    }

    // the cached #[intents] field, while it's still there and still one
    if let Some(field) = graph.intent_executor.clone() {
        if let Some(executor) = executor_of(graph, &field) { return Ok(Some(executor)); }
        graph.intent_executor = None;
    }

    // find it: fields declared with #[intents] (a confined sealed part can't declare itself the executor)
    let confined = !graph.seals.confines.is_empty();
    let mut found = Vec::new();
    for (dref, data) in &graph.data {
        if let Some(field) = data.data.as_dyn_any().downcast_ref::<Field>() {
            if field.attributes.contains_key(INTENTS_ATTR.as_str()) && field.value.try_obj().is_some() && !(confined && !graph.func_confines(dref).is_empty()) {
                found.push(dref.clone());
            }
        }
    }
    if found.len() > 1 {
        let mut paths = found.iter().filter_map(|dref| {
            let data = dref.data(graph)?;
            let node = data.nodes.iter().next()?;
            Some(format!("{}.{}", node.node_path(graph, true)?.join("."), data.name))
        }).collect::<Vec<_>>();
        paths.sort();
        return Err(Error::Custom(ArcStr::from(format!("more than one intent executor (#[intents]): {}", paths.join(", ")))));
    }
    let Some(field) = found.pop() else { return Ok(None) };
    graph.intent_executor = Some(field.clone());
    Ok(executor_of(graph, &field))
}

/// The object a #[intents] field holds, if it still does.
fn executor_of(graph: &Graph, field: &DataRef) -> Option<Variable> {
    let field = graph.get_stof_data::<Field>(field)?;
    if !field.attributes.contains_key(INTENTS_ATTR.as_str()) { return None; }
    let obj = field.value.try_obj()?;
    if !obj.node_exists(graph) { return None; }
    Some(Variable::val(Val::Obj(obj)))
}


/// Std.lib_funcs(lib) -> list
pub fn std_lib_funcs() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "lib_funcs".into(),
        is_async: false,
        docs: r#"# Std::lib_funcs(lib: str) -> list
The functions a library has, as their signatures (Ex. `Str::split(val: str, sep: str = ..)`, with its return type when the library declares one), sorted. Empty for a library the document doesn't have. Signatures come from the functions themselves, so they're there in every build (docs aren't), Ex. to tell a model writing Stof what a host's library can do.
```rust
assert(lib_funcs('Str').contains('Str::upper(val: str)'));
```"#.into(),
        params: crate::params![
            Param { name: "lib".into(), param_type: Type::Str, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(LibFuncsIns {}));
            Ok(instructions)
        })
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Push a library's function signatures.
pub struct LibFuncsIns {}
#[typetag::serde(name = "LibFuncsIns")]
impl Instruction for LibFuncsIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let lib = match env.stack.pop().map(|var| var.get()) {
            Some(Val::Str(lib)) => lib,
            _ => return Err(Error::Custom(literal!("Std::lib_funcs needs a library's name"))),
        };
        let mut signatures = Vec::new();
        if let Some(funcs) = graph.libfuncs.get(lib.as_str()) {
            for call in funcs.values() {
                signatures.push(lib_signature(&call.libfunc));
            }
        }
        signatures.sort();
        let items = signatures.into_iter().map(|sig| crate::runtime::Item::new(Val::from(sig.as_str()))).collect();
        env.stack.push(Variable::val(Val::List(Box::new(items))));
        Ok(None)
    }
}

/// A library function's signature, Ex. `async Http::fetch(url: str, method: str = ..) -> map`.
fn lib_signature(func: &LibFunc) -> String {
    let mut params = func.params.iter().map(|param| {
        let ty = param.param_type.type_of();
        let default = if param.default.is_some() { " = .." } else { "" };
        if ty.is_empty() || ty == "void" { format!("{}{default}", param.name.as_ref()) } else { format!("{}: {ty}{default}", param.name.as_ref()) }
    }).collect::<Vec<_>>();
    if func.unbounded_args { params.push("..".into()); }
    let returns = func.return_type.as_ref().map(|ty| format!(" -> {}", ty.type_of())).unwrap_or_default();
    let prefix = if func.is_async { "async " } else { "" };
    format!("{prefix}{}::{}({}){returns}", func.library, func.name, params.join(", "))
}
