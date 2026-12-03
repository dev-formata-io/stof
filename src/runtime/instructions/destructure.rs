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

use crate::runtime::Item;
use std::sync::Arc;
use arcstr::ArcStr;
use serde::{Deserialize, Serialize};
use crate::{model::{Field, Graph}, runtime::{instruction::{Instruction, Instructions}, instructions::{nullcheck::NullcheckIns, Base, POP_STACK}, proc::ProcEnv, Error, Type, Val, Variable}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// What a destructuring declaration takes apart.
pub enum Pattern {
    /// A variable ("_" ignores the value).
    Name(ArcStr),
    /// Fields of an object, or string keys of a map: (field, target, default).
    /// `{ a, b: other, c = 1, d: { e } }`
    Fields(Vec<(ArcStr, Pattern, Option<Arc<dyn Instruction>>)>),
    /// Items of a list or tuple, by position: (target, default).
    /// `[first, second]`, `(key, value)`
    Items(Vec<(Pattern, Option<Arc<dyn Instruction>>)>),
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Destructuring declaration: takes the value on the stack apart into variables.
/// A missing field or item is null (or its default, if it has one); a value of the wrong kind is an error.
pub struct DestructureIns {
    pub pattern: Pattern,
    pub is_const: bool,
}
#[typetag::serde(name = "DestructureIns")]
impl Instruction for DestructureIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        destructure(&self.pattern, if self.is_const { Bind::Const } else { Bind::Let }, env, graph)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Destructuring assignment (`[a, b] = [b, a];`, `(key, value) = pair;`): takes the value on the stack apart into
/// variables (or fields, Ex. `self.x`) that already exist, assigning each as `a = v` does. The whole value is taken
/// first, so `[a, b] = [b, a]` swaps.
pub struct DestructureAssignIns {
    pub pattern: Pattern,
}
#[typetag::serde(name = "DestructureAssignIns")]
impl Instruction for DestructureAssignIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        destructure(&self.pattern, Bind::Assign, env, graph)
    }
}


#[derive(Clone, Copy, PartialEq)]
/// What a destructuring does with each part: declares a variable (`let`, `const`) or assigns one.
enum Bind {
    Let,
    Const,
    Assign,
}

/// Take the value on the stack apart by a pattern, into instructions that bind each part.
fn destructure(pattern: &Pattern, mode: Bind, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
    {
        let Some(var) = env.stack.pop() else { return Err(Error::StackError); };
        let value = var.get();
        let mut instructions = Instructions::default();
        match pattern {
            Pattern::Name(name) => {
                bind(mode, &mut instructions, Some(var), &Pattern::Name(name.clone()), &None);
            },
            Pattern::Fields(fields) => {
                // code confined to part of the document (see model::seal::Confine) can only read objects it may reach
                if let Val::Obj(obj) = &value {
                    if !graph.confined_reaches(obj) {
                        let name = obj.node(graph).map(|node| node.name.to_string()).unwrap_or_default();
                        return Err(Error::Sealed(format!("this sealed part can't read '{name}': it's outside what the part may reach")));
                    }
                }
                for (key, target, default) in fields {
                    let part = match &value {
                        Val::Obj(obj) => Field::field(graph, obj, key)
                            .and_then(|dref| graph.get_stof_data::<Field>(&dref).map(|field| {
                                // private fields read as null outside their object (like `obj.field`)
                                if field.is_private() && !dref.data_nodes(graph).contains(&env.self_ptr()) { return Variable::val(Val::Null); }
                                graph.field_var(&dref, &field.value, false)
                            })),
                        Val::Map(map) => map.get(&Item::new(Val::Str(key.clone()))).map(|value| Variable::refval(value.duplicate(false))),
                        other => return Err(cannot_destructure(other, graph, "fields", "an object or map")),
                    };
                    bind(mode, &mut instructions, part, target, default);
                }
            },
            Pattern::Items(items) => {
                let (Val::List(values) | Val::Tup(values)) = &value else {
                    return Err(cannot_destructure(&value, graph, "items", "a list or tuple"));
                };
                for (index, (target, default)) in items.iter().enumerate() {
                    let part = values.get(index).map(|value| Variable::from_item(value.clone()));
                    bind(mode, &mut instructions, part, target, default);
                }
            },
        }
        Ok(Some(instructions))
    }
}

/// Instructions that declare (or assign) a target with a part (null if missing, then its default).
fn bind(mode: Bind, instructions: &mut Instructions, part: Option<Variable>, target: &Pattern, default: &Option<Arc<dyn Instruction>>) {
    {
        let part: Arc<dyn Instruction> = Arc::new(Base::Variable(part.unwrap_or_else(|| Variable::val(Val::Null))));
        match default {
            Some(default) => instructions.push(Arc::new(NullcheckIns::new(part, default.clone()))),
            None => instructions.push(part),
        }
        match target {
            Pattern::Name(name) if name == "_" => instructions.push(POP_STACK.clone()),
            Pattern::Name(name) => instructions.push(match mode {
                Bind::Const => Arc::new(Base::DeclareConstVar(name.clone(), Type::Void.into())),
                Bind::Let => Arc::new(Base::DeclareVar(name.clone(), Type::Void.into())),
                Bind::Assign => Arc::new(Base::SetVariable(name.clone())),
            }),
            pattern => instructions.push(match mode {
                Bind::Assign => Arc::new(DestructureAssignIns { pattern: pattern.clone() }),
                _ => Arc::new(DestructureIns { pattern: pattern.clone(), is_const: mode == Bind::Const }),
            }),
        }
    }
}

fn cannot_destructure(value: &Val, graph: &Graph, what: &str, expected: &str) -> Error {
    Error::Custom(format!("cannot destructure {what} from a {} (expected {expected})", value.spec_type(graph).rt_type_of(graph)).into())
}
