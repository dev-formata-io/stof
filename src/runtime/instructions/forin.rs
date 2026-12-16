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


//! A `for (x in iterable)` loop's own steps, run natively: what its parsed instructions do (see
//! parser::statement::forin), without a lookup or an expression for each. Anything they don't cover (Ex. an object
//! iterable, with its own `at`, or a loop variable the body made something else) runs those instructions instead.

use std::sync::Arc;
use arcstr::{literal, ArcStr};
use serde::{Deserialize, Serialize};
use crate::{model::Graph, runtime::{instruction::{Instruction, Instructions}, proc::ProcEnv, Error, Num, Val, Variable}};


const ITERABLE: ArcStr = literal!("iterable");
const LENGTH: ArcStr = literal!("length");
const INDEX: ArcStr = literal!("index");
const FIRST: ArcStr = literal!("first");
const LAST: ArcStr = literal!("last");

/// An int variable's value.
fn int_var(env: &ProcEnv, name: &str) -> Option<i64> {
    match &*env.table.get(name)?.read() {
        Val::Num(Num::Int(value)) => Some(*value),
        _ => None,
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// The next item: `iterable.at(index)`, the call `fallback` makes (a value library's `at`, Ex. List.at), without
/// finding it by name.
pub struct ForInItem {
    pub fallback: Arc<dyn Instruction>,
    pub as_ref: bool,
}
#[typetag::serde(name = "ForInItem")]
impl Instruction for ForInItem {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let fallback = || Ok(Some(Instructions::from(self.fallback.clone())));
        if !graph.confined.is_empty() { return fallback(); } // a confined call checks what it gives a library
        if int_var(env, &INDEX).is_none() { return fallback(); }
        let Some(cell) = env.table.share(&ITERABLE) else { return fallback(); };
        let lib = {
            let val = cell.read();
            match &*val {
                Val::List(_) | Val::Map(_) | Val::Set(_) | Val::Tup(_) | Val::Str(_) => val.lib_name(graph),
                _ => return fallback(),
            }
        };
        let Some(func) = graph.libfunc(&lib, "at") else { return fallback(); };
        if func.is_async || func.args_to_symbol_table || func.params.len() != 2 { return fallback(); }

        // as the call would: the value it's on (cast to the first parameter's type), then the index (its cast runs
        // first below), then the function's own instructions
        let mut receiver = Variable::refval(cell);
        if !func.params[0].param_type.empty() {
            receiver.cast(&func.params[0].param_type, graph, Some(env.self_ptr()))?;
        }
        let Some(index) = env.table.load(&INDEX, false) else { return fallback(); };
        let mut instructions = Instructions::default();
        if let Some(Some(cast)) = func.arg_casts.get(1) { instructions.push(cast.clone()); }
        let made = func.func.as_ref()(self.as_ref, 2, env, graph)?;
        instructions.instructions.extend(made.instructions);
        if let Some(cast) = &func.return_cast { instructions.push(cast.clone()); }
        env.stack.push(receiver);
        env.stack.push(index);
        Ok(Some(instructions))
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// After each pass: `index += 1; first = false; last = index == length - 1`, as `fallback` (those statements) does.
pub struct ForInStep {
    pub fallback: Arc<dyn Instruction>,
}
#[typetag::serde(name = "ForInStep")]
impl Instruction for ForInStep {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let (Some(index), Some(length)) = (int_var(env, &INDEX), int_var(env, &LENGTH)) else {
            return Ok(Some(Instructions::from(self.fallback.clone())));
        };
        let (Some(next), Some(end)) = (index.checked_add(1), length.checked_sub(1)) else {
            return Ok(Some(Instructions::from(self.fallback.clone())));
        };
        if env.table.get(&FIRST).is_none() || env.table.get(&LAST).is_none() {
            return Ok(Some(Instructions::from(self.fallback.clone())));
        }
        let context = Some(env.self_ptr());
        env.table.set(&INDEX, &Variable::val(Val::Num(Num::Int(next))), graph, context.clone())?;
        env.table.set(&FIRST, &Variable::val(Val::Bool(false)), graph, context.clone())?;
        env.table.set(&LAST, &Variable::val(Val::Bool(next == end)), graph, context)?;
        Ok(None)
    }
}
