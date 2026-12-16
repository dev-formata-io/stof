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
use std::{mem::swap, ops::{Deref, DerefMut}, sync::Arc, time::Duration};
use arcstr::{literal, ArcStr};
use imbl::{vector, OrdSet, Vector};
use lazy_static::lazy_static;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
#[cfg(feature = "log")]
use crate::model::stof_std::print::{std_log_debug, std_log_error, std_log_info, std_log_trace, std_log_warn};
use crate::{model::{Field, Func, Graph, Profile, Prototype, SELF_STR_KEYWORD, SPath, SUPER_STR_KEYWORD, stof_std::{assert::{assert, assert_eq, assert_neq, assert_not, assert_not_null, assert_null, throw}, containers::{std_copy, std_drop, std_funcs, std_list, std_map, std_set, std_shallow_drop, std_swap}, exit::stof_exit, ops::{std_blobify, std_callstack, std_format_content_type, std_formats, std_graph_id, std_has_format, std_has_lib, std_libs, std_max, std_min, std_inf, std_nan, std_nanoid, std_random, std_sha256, std_parse, std_peek, std_stringify, std_trace, std_tracestack}, print::{dbg, err, pln, prompt, string, xmltag}, sleep::stof_sleep}}, runtime::{Error, Prompt, Type, Units, Val, Variable, instruction::{Instruction, Instructions}, instructions::{Base, EXIT, call::FuncCall, list::{NEW_LIST, PUSH_LIST}, map::{NEW_MAP, PUSH_MAP}, set::{NEW_SET, PUSH_SET}}, memory, proc::ProcEnv}};

#[cfg(feature = "system")]
use crate::model::stof_std::ops::{std_env, std_set_env, std_remove_env, std_env_vars};

mod print;
mod sleep;
mod assert;
mod exit;
mod containers;
mod ops;
mod computed;
mod sealing;
pub mod import;
pub mod load;
pub mod intent;


/// Add the std library to a graph.
pub fn stof_std_lib(graph: &mut Graph) {
    graph.insert_libfunc(string());
    graph.insert_libfunc(xmltag());
    graph.insert_libfunc(prompt());
    graph.insert_libfunc(pln());
    graph.insert_libfunc(dbg());
    graph.insert_libfunc(err());
    graph.insert_libfunc(stof_sleep());
    graph.insert_libfunc(throw());
    graph.insert_libfunc(stof_exit());

    graph.insert_libfunc(assert());
    graph.insert_libfunc(assert_not());
    graph.insert_libfunc(assert_eq());
    graph.insert_libfunc(assert_neq());
    graph.insert_libfunc(assert_null());
    graph.insert_libfunc(assert_not_null());

    graph.insert_libfunc(std_list());
    graph.insert_libfunc(std_set());
    graph.insert_libfunc(std_map());

    graph.insert_libfunc(std_copy());
    graph.insert_libfunc(std_swap());
    graph.insert_libfunc(std_drop());
    graph.insert_libfunc(std_shallow_drop());

    graph.insert_libfunc(std_funcs());

    graph.insert_libfunc(std_parse());
    graph.insert_libfunc(std_stringify());
    graph.insert_libfunc(std_blobify());

    graph.insert_libfunc(std_has_format());
    graph.insert_libfunc(std_formats());
    graph.insert_libfunc(std_format_content_type());

    graph.insert_libfunc(std_has_lib());
    graph.insert_libfunc(std_libs());

    graph.insert_libfunc(std_nanoid());
    graph.insert_libfunc(std_random());
    graph.insert_libfunc(std_sha256());
    graph.insert_libfunc(ops::std_from_json());
    graph.insert_libfunc(ops::std_to_json());
    graph.insert_libfunc(sealing::std_seal());
    graph.insert_libfunc(sealing::std_digest());
    graph.insert_libfunc(sealing::std_sealed());
    graph.insert_libfunc(import::std_import());
    graph.insert_libfunc(import::std_imported());
    graph.insert_libfunc(load::std_load());
    graph.insert_libfunc(intent::std_intent());
    graph.insert_libfunc(intent::std_intent_executor());
    graph.insert_libfunc(intent::std_lib_funcs());
    graph.insert_libfunc(std_graph_id());
    graph.insert_libfunc(std_inf());
    graph.insert_libfunc(std_nan());

    graph.insert_libfunc(std_max());
    graph.insert_libfunc(std_min());

    graph.insert_libfunc(std_callstack());
    graph.insert_libfunc(std_trace());
    graph.insert_libfunc(std_peek());
    graph.insert_libfunc(std_tracestack());

    #[cfg(feature = "log")]
    graph.insert_libfunc(std_log_error());
    #[cfg(feature = "log")]
    graph.insert_libfunc(std_log_warn());
    #[cfg(feature = "log")]
    graph.insert_libfunc(std_log_info());
    #[cfg(feature = "log")]
    graph.insert_libfunc(std_log_debug());
    #[cfg(feature = "log")]
    graph.insert_libfunc(std_log_trace());
}


/// Library name.
pub(crate) const STD_LIB: ArcStr = literal!("Std");


// Static instructions.
lazy_static! {
    /// The attributes of a #[dropped] function (Func::functions filter), made once.
    pub(self) static ref DROPPED_ATTRS: Option<FxHashSet<String>> = Some(FxHashSet::from_iter(["dropped".to_string()]));
    pub(self) static ref XMLTAG: Arc<dyn Instruction> = Arc::new(StdIns::XmlTag);
    pub(self) static ref SLEEP: Arc<dyn Instruction> = Arc::new(StdIns::Sleep);
    pub(crate) static ref THROW: Arc<dyn Instruction> = Arc::new(StdIns::Throw);
    pub(self) static ref ASSERT: Arc<dyn Instruction> = Arc::new(StdIns::Assert);
    pub(self) static ref ASSERT_NOT: Arc<dyn Instruction> = Arc::new(StdIns::AssertNot);
    pub(self) static ref ASSERT_EQ: Arc<dyn Instruction> = Arc::new(StdIns::AssertEq);
    pub(self) static ref ASSERT_NEQ: Arc<dyn Instruction> = Arc::new(StdIns::AssertNeq);
    pub(self) static ref ASSERT_NULL: Arc<dyn Instruction> = Arc::new(StdIns::AssertNull);
    pub(self) static ref ASSERT_NOT_NULL: Arc<dyn Instruction> = Arc::new(StdIns::AssertNotNull);

    pub(crate) static ref COPY: Arc<dyn Instruction> = Arc::new(StdIns::Copy);
    pub(self) static ref SWAP: Arc<dyn Instruction> = Arc::new(StdIns::Swap);

    pub(self) static ref FUNCTIONS: Arc<dyn Instruction> = Arc::new(StdIns::Functions);

    pub(self) static ref PARSE: Arc<dyn Instruction> = Arc::new(StdIns::Parse);
    pub(self) static ref BLOBIFY: Arc<dyn Instruction> = Arc::new(StdIns::Blobify);
    pub(self) static ref STRINGIFY: Arc<dyn Instruction> = Arc::new(StdIns::Stringify);

    pub(self) static ref HAS_FORMAT: Arc<dyn Instruction> = Arc::new(StdIns::HasFormat);
    pub(self) static ref FORMATS: Arc<dyn Instruction> = Arc::new(StdIns::Formats);
    pub(self) static ref FORMAT_CONTENT_TYPE: Arc<dyn Instruction> = Arc::new(StdIns::FormatContentType);
    pub(self) static ref HAS_LIB_FUNC: Arc<dyn Instruction> = Arc::new(StdIns::HasLibFunc);
    pub(self) static ref LIBS: Arc<dyn Instruction> = Arc::new(StdIns::Libs);
    pub(self) static ref NANO_ID: Arc<dyn Instruction> = Arc::new(StdIns::NanoId);
    pub(self) static ref RANDOM: Arc<dyn Instruction> = Arc::new(StdIns::Random);
    pub(self) static ref GRAPH_ID: Arc<dyn Instruction> = Arc::new(StdIns::GraphId);
    pub(self) static ref CALLSTACK: Arc<dyn Instruction> = Arc::new(StdIns::Callstack);
}

#[cfg(feature = "system")]
lazy_static! {
    pub(self) static ref ENV: Arc<dyn Instruction> = Arc::new(StdIns::Env);
    pub(self) static ref SET_ENV: Arc<dyn Instruction> = Arc::new(StdIns::SetEnv);
    pub(self) static ref REMOVE_ENV: Arc<dyn Instruction> = Arc::new(StdIns::RemoveEnv);
    pub(self) static ref ENV_MAP: Arc<dyn Instruction> = Arc::new(StdIns::EnvMap);
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Standard Lib Instruction.
pub enum StdIns {
    String(usize),
    Pln(usize),
    Dbg(usize),
    Err(usize),

    /// xml(text: str, tag: str) -> str<br>
    /// xml('hello', 'msg') -> '\<msg>hello\</msg>'
    XmlTag,

    /// prompt(text: str, tag?: str) -> prompt
    Prompt(usize),

    Throw,
    Sleep,

    Exit(usize),

    Assert,
    AssertNot,
    AssertEq,
    AssertNeq,
    AssertNull,
    AssertNotNull,

    List(usize),
    Set(usize),
    Map(usize),

    Copy,
    Swap,

    Functions,

    ObjDropped(usize),
    Drop(usize),
    ShallowDrop(usize),

    Parse,
    Blobify,
    Stringify,

    HasFormat,
    Formats,
    FormatContentType,

    Libs,
    HasLibFunc,

    NanoId,
    Random,
    Sha256,
    GraphId,

    Min(usize),
    Max(usize),

    Callstack,
    Trace(usize),
    Peek(usize),
    TraceStack,

    #[cfg(feature = "system")]
    Env,
    #[cfg(feature = "system")]
    SetEnv,
    #[cfg(feature = "system")]
    RemoveEnv,
    #[cfg(feature = "system")]
    EnvMap,

    #[cfg(feature = "log")]
    ErrorLog(usize),
    #[cfg(feature = "log")]
    WarnLog(usize),
    #[cfg(feature = "log")]
    InfoLog(usize),
    #[cfg(feature = "log")]
    DebugLog(usize),
    #[cfg(feature = "log")]
    TraceLog(usize),

    FromJson,
    ToJson,
}
/// A value as plain data for to_json: objects become maps of their fields (keys in order), sets lists, functions
/// are left out of maps and objects (null elsewhere), and whole floats become integers (JSON has one kind of number,
/// and APIs read a whole number as an integer). Tuples are written as they are.
fn json_plain(graph: &mut Graph, val: Val) -> Result<Val, Error> {
    let keep = |val: &Val| !matches!(val, Val::Fn(_));
    match val {
        Val::Num(num) => {
            match num {
                crate::runtime::Num::Float(v) | crate::runtime::Num::Units(v, _) if v == v.floor() && v.abs() < 9007199254740992. => {
                    Ok(Val::Num(crate::runtime::Num::Int(v as i64)))
                },
                num => Ok(Val::Num(num)),
            }
        },
        Val::Fn(_) => Ok(Val::Null),
        Val::Obj(nref) => {
            if !graph.confined_reaches(&nref) { return Err(Error::FuncArgsInfo("to_json can't read an object out of this code's reach".into())); }
            let mut out = imbl::OrdMap::default();
            for (name, dref) in Field::fields(graph, &nref) {
                let value = match graph.get_stof_data::<Field>(&dref) {
                    Some(field) => graph.field_val(&dref, &field.value, false).read().clone(),
                    None => continue,
                };
                if keep(&value) { out.insert(Item::new(Val::Str(name.into())), Item::new(json_plain(graph, value)?)); }
            }
            Ok(Val::Map(out))
        },
        Val::Map(map) => {
            let mut out = imbl::OrdMap::default();
            for (key, item) in map {
                let value = item.read().clone();
                if keep(&value) { out.insert(key, Item::new(json_plain(graph, value)?)); }
            }
            Ok(Val::Map(out))
        },
        Val::List(items) => {
            let mut out = Vector::default();
            for item in items.into_iter() { out.push_back(Item::new(json_plain(graph, item.read().clone())?)); }
            Ok(Val::List(Box::new(out)))
        },
        Val::Set(items) => {
            let mut out = Vector::default();
            for item in items.into_iter() { out.push_back(Item::new(json_plain(graph, item.read().clone())?)); }
            Ok(Val::List(Box::new(out)))
        },
        val => Ok(val),
    }
}

/// Write a line to standard output (the browser or Node console with the js feature, where stdout goes nowhere).
fn print_line(line: &str) {
    #[cfg(feature = "js")]
    web_sys::console::log_1(&line.into());
    #[cfg(not(feature = "js"))]
    println!("{line}");
}

/// Write a line to standard error (console.error with the js feature).
fn print_error_line(line: &str) {
    #[cfg(feature = "js")]
    web_sys::console::error_1(&line.into());
    #[cfg(not(feature = "js"))]
    eprintln!("{line}");
}


#[typetag::serde(name = "StdIns")]
impl Instruction for StdIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions> , Error> {
        match self {
            Self::String(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }

                let out = format!("{}", output.join(sep));
                env.stack.push(Variable::val(Val::Str(out.into())));
            },
            Self::Pln(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                if !graph.quiet { print_line(&output.join(sep)); }
            },
            Self::Dbg(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().debug(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                if !graph.quiet { print_line(&output.join(sep)); }
            },
            Self::Err(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                if !graph.quiet { print_error_line(&output.join(sep)); }
            }
            
            // xml(text: str, tag: str) -> str
            Self::XmlTag => {
                if let Some(tag_var) = env.stack.pop() {
                    if let Some(text_var) = env.stack.pop() {
                        let tag = tag_var.read().print(&graph);
                        let text = text_var.read().print(&graph);
                        env.stack.push(Variable::val(Val::Str(format!("<{tag}>{text}</{tag}>").into())));
                    }
                }
            },
            Self::Prompt(arg_count) => {
                let mut additional_prompts = Vector::default();
                if *arg_count > 2 {
                    for _ in 0..(*arg_count - 2) {
                        if let Some(var) = env.stack.pop() {
                            match var.read().deref() {
                                Val::Prompt(prompt) => {
                                    additional_prompts.push_front((**prompt).clone());
                                },
                                val => {
                                    additional_prompts.push_front(Prompt::from(val.print(&graph)));
                                }
                            }
                        }
                    }
                }
                if let Some(tag_var) = env.stack.pop() {
                    if let Some(text_var) = env.stack.pop() {
                        match tag_var.read().deref() {
                            Val::Str(tag) => {
                                env.stack.push(Variable::val(Val::Prompt(Box::new(Prompt {
                                    text: text_var.read().print(&graph).into(),
                                    tag: Some(tag.clone()),
                                    prompts: additional_prompts,
                                }))));
                            },
                            _ => {
                                let mut prompt = Prompt::from(text_var.read().print(&graph));
                                prompt.prompts = additional_prompts;
                                env.stack.push(Variable::val(Val::Prompt(prompt.into())));
                            }
                        }
                    }
                }
            },
            
            Self::Sleep => {
                let duration;
                if let Some(mut val) = env.stack.pop() {
                    if let Some(num) = val.write().try_num() {
                        duration = num.float(Some(Units::Milliseconds));
                    } else {
                        return Err(Error::StackError);
                    }
                } else {
                    return Err(Error::StackError);
                }

                let mut sleep = Duration::from_millis(duration.abs() as u64);
                // confined code sleeps no longer than its time has left (and then runs out of it)
                if let Some(left) = graph.confined.iter().filter_map(|reach| reach.deadline).min().map(|deadline| deadline.saturating_duration_since(web_time::Instant::now())) {
                    if left < sleep { sleep = left + Duration::from_millis(1); }
                }
                let mut instructions = Instructions::default();
                instructions.push(Arc::new(Base::CtrlSleepFor(sleep)));
                return Ok(Some(instructions));
            },

            Self::Exit(arg_count) => {
                let mut instructions = Instructions::default();

                if *arg_count < 1 {
                    instructions.push(EXIT.clone());
                } else {
                    let mut promises = Vec::new();
                    for _ in 0..*arg_count {
                        if let Some(var) = env.stack.pop() {
                            if var.try_promise().is_some() {
                                promises.push(var);
                            }
                        }
                    }
                    for promise in promises.into_iter().rev() {
                        instructions.push(Arc::new(Base::Variable(promise)));
                        instructions.push(EXIT.clone());
                    }
                }

                return Ok(Some(instructions));
            },

            Self::Throw => {
                if let Some(val) = env.stack.pop() {
                    return Err(Error::Thrown(val.get()));
                } else {
                    return Err(Error::Thrown(Val::Null));
                }
            },

            Self::Assert => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if !val.read().truthy() {
                        let detail = format!("'{}' is not truthy", val.read().print(&graph));
                        return Err(Error::AssertFailed(with_message(message, detail)));
                    }
                }
            },
            Self::AssertNot => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if val.read().truthy() {
                        let detail = format!("'{}' is truthy", val.read().print(&graph));
                        return Err(Error::AssertNotFailed(with_message(message, detail)));
                    }
                }
            },
            Self::AssertEq => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if let Some(other) = env.stack.pop() {
                        if let Ok(res) = val.equal(&other) {
                            if !res.read().truthy() {
                                let detail = format!("'{}' does not equal '{}'", other.read().print(&graph), val.read().print(&graph));
                                return Err(Error::AssertEqFailed(with_message(message, detail)));
                            }
                        }
                    }
                }
            },
            Self::AssertNull => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if !val.read().empty() {
                        let detail = format!("'{}' is not null", val.read().print(&graph));
                        return Err(Error::AssertFailed(with_message(message, detail)));
                    }
                }
            },
            Self::AssertNotNull => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if val.read().empty() {
                        return Err(Error::AssertNotFailed(with_message(message, "value is null".into())));
                    }
                }
            },
            Self::AssertNeq => {
                let message = assert_message(env, graph);
                if let Some(val) = env.stack.pop() {
                    if let Some(other) = env.stack.pop() {
                        if let Ok(res) = val.equal(&other) {
                            if res.read().truthy() {
                                let detail = format!("'{}' equals '{}'", other.read().print(&graph), val.read().print(&graph));
                                return Err(Error::AssertNotEqFailed(with_message(message, detail)));
                            }
                        }
                    }
                }
            },

            Self::List(arg_count) => {
                let mut instructions = Instructions::default();
                instructions.push(NEW_LIST.clone());

                let mut args = Vec::new();
                for _ in 0..*arg_count {
                    args.push(env.stack.pop().unwrap());
                }
                for arg in args.into_iter().rev() {
                    instructions.push(Arc::new(Base::Variable(arg)));
                    instructions.push(PUSH_LIST.clone());
                }

                return Ok(Some(instructions));
            },
            Self::Set(arg_count) => {
                let mut instructions = Instructions::default();
                instructions.push(NEW_SET.clone());

                let mut args = Vec::new();
                for _ in 0..*arg_count {
                    args.push(env.stack.pop().unwrap());
                }
                for arg in args.into_iter().rev() {
                    instructions.push(Arc::new(Base::Variable(arg)));
                    instructions.push(PUSH_SET.clone());
                }

                return Ok(Some(instructions));
            },
            Self::Map(arg_count) => {
                let mut instructions = Instructions::default();
                instructions.push(NEW_MAP.clone());

                let mut args = Vec::new();
                for _ in 0..*arg_count {
                    args.push(env.stack.pop().unwrap());
                }
                for arg in args.into_iter().rev() {
                    match arg.read().deref() {
                        Val::Tup(vals) => {
                            if vals.len() == 2 {
                                instructions.push(Arc::new(Base::Variable(Variable::refval(vals[0].duplicate(false)))));
                                instructions.push(Arc::new(Base::Variable(Variable::refval(vals[1].duplicate(false)))));
                                instructions.push(PUSH_MAP.clone());
                            } else {
                                return Err(Error::MapConstructor("map init must have a key-value pair in the form of a list or tuple".into()));
                            }
                        },
                        Val::List(vals) => {
                            if vals.len() == 2 {
                                instructions.push(Arc::new(Base::Variable(Variable::refval(vals[0].duplicate(false)))));
                                instructions.push(Arc::new(Base::Variable(Variable::refval(vals[1].duplicate(false)))));
                                instructions.push(PUSH_MAP.clone());
                            } else {
                                return Err(Error::MapConstructor("map init must have a key-value pair in the form of a list or tuple".into()));
                            }
                        },
                        _ => {
                            return Err(Error::MapConstructor("unrecognized map init value (has to be a tuple or list with a key and value)".into()));
                        }
                    }
                }

                return Ok(Some(instructions));
            },

            Self::Copy => {
                if let Some(var) = env.stack.pop() {
                    env.stack.push(var.deep_copy(graph, Some(env.self_ptr())));
                }
            },
            Self::Swap => {
                if let Some(first) = env.stack.pop() {
                    if let Some(second) = env.stack.pop() {
                        let (mut first, mut second) = (first, second);
                        if first.is_slot() || second.is_slot() {
                            // a reference to an item: each place gets the other's value (as assigning it would), so
                            // a copy of the collection made before keeps its items
                            if first.same_cell(&second) { return Ok(None); }
                            if first.would_hold_var(&second) || second.would_hold_var(&first) {
                                return Err(Error::Custom(crate::runtime::HOLDS_ITSELF.into()));
                            }
                            let (a, b) = (first.get(), second.get());
                            first.replace(b)?;
                            second.replace(a)?;
                            for obj in [first.try_obj(), second.try_obj()].into_iter().flatten() {
                                graph.add_field_holder(&obj, None);
                            }
                        } else if !first.same_cell(&second) {
                            // swapped in place: neither may then hold itself (Ex. swap(a, b) with b = [a])
                            if first.would_hold_var(&second) || second.would_hold_var(&first) {
                                return Err(Error::Custom(crate::runtime::HOLDS_ITSELF.into()));
                            }
                            // either value can end up in a field (swapped in place): their holders aren't known
                            for obj in [first.try_obj(), second.try_obj()].into_iter().flatten() {
                                graph.add_field_holder(&obj, None);
                            }
                            let mut first = first.write();
                            let mut second = second.write();

                            let first = first.deref_mut();
                            let second = second.deref_mut();
                            
                            swap(first, second);
                        }
                    }
                }
            },

            Self::Functions => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            let functions = Func::all_functions(&graph, &None)
                                .into_iter()
                                .map(|dref| Item::new(Val::Fn(dref.into())))
                                .collect::<Vector<_>>();
                            env.stack.push(Variable::val(Val::List(Box::new(functions))));
                            return Ok(None);
                        },
                        Val::Str(attr) => {
                            let mut attributes = FxHashSet::default();
                            attributes.insert(attr.to_string());
                            let functions = Func::all_functions(&graph, &Some(attributes))
                                .into_iter()
                                .map(|dref| Item::new(Val::Fn(dref.into())))
                                .collect::<Vector<_>>();
                            env.stack.push(Variable::val(Val::List(Box::new(functions))));
                            return Ok(None);
                        },
                        Val::Tup(attrs) |
                        Val::List(attrs) => {
                            let mut attributes = FxHashSet::default();
                            for attr in attrs.iter() {
                                match attr.read().deref() {
                                    Val::Str(attr) => { attributes.insert(attr.to_string()); },
                                    _ => {}
                                }
                            }
                            let functions = Func::all_functions(&graph, &Some(attributes))
                                .into_iter()
                                .map(|dref| Item::new(Val::Fn(dref.into())))
                                .collect::<Vector<_>>();
                            env.stack.push(Variable::val(Val::List(Box::new(functions))));
                            return Ok(None);
                        },
                        Val::Set(attrs) => {
                            let mut attributes = FxHashSet::default();
                            for attr in attrs {
                                match attr.read().deref() {
                                    Val::Str(attr) => { attributes.insert(attr.to_string()); },
                                    _ => {}
                                }
                            }
                            let functions = Func::all_functions(&graph, &Some(attributes))
                                .into_iter()
                                .map(|dref| Item::new(Val::Fn(dref.into())))
                                .collect::<Vector<_>>();
                            env.stack.push(Variable::val(Val::List(Box::new(functions))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                return Err(Error::StdFunctions);
            },
            Self::ObjDropped(arg_count) => {
                // the values stay on the stack (Drop takes them next): read them in place, last argument first
                let Some(start) = env.stack.len().checked_sub(*arg_count) else { return Err(Error::StackError); };

                // If the variable is an object, call all #[dropped] on that object
                let mut instructions = Instructions::default();
                for var in env.stack[start..].iter().rev() {
                    if let Some(obj) = var.try_obj() {
                        let mut names = FxHashSet::default();
                        for func in Func::functions(&graph, &obj, &DROPPED_ATTRS, false) {
                            names.insert(func.data_name(graph).unwrap());
                        }
                        if Prototype::prototype_node(graph, &obj).is_some() {
                            for obj in Prototype::prototype_nodes(&graph, &obj, true) {
                                for func in Func::functions(&graph, &obj, &DROPPED_ATTRS, false) {
                                    names.insert(func.data_name(graph).unwrap());
                                }
                            }
                        }
                        for name in names {
                            // the call is on this object (not the value on top of the stack, which is the last one
                            // when several are dropped at once)
                            instructions.push(Arc::new(Base::Literal(Val::Obj(obj.clone()))));
                            instructions.push(Arc::new(FuncCall {
                                func: None,
                                search: Some(name.as_ref().into()),
                                stack: true,
                                as_ref: false,
                                cnull: false,
                                args: vector![], // no args for a constructor
                                oself: None,
                                site: Default::default(),
                            }));
                        }
                    }
                }

                if instructions.instructions.is_empty() { return Ok(None); }
                return Ok(Some(instructions));
            },
            Self::Drop(arg_count) => {
                let mut vars = Vec::new();
                for _ in 0..*arg_count {
                    vars.push(env.stack.pop().unwrap());
                }
                let mut results = Vector::default();
                for var in vars.into_iter().rev() {
                    match var.read().deref() {
                        Val::Str(path) => {
                            let mut context = None;
                            if path.starts_with(SELF_STR_KEYWORD.as_str()) || path.starts_with(SUPER_STR_KEYWORD.as_str()) {
                                context = Some(env.self_ptr());
                            }
                            let dropped = graph.drop_path(path.as_str(), context, false);
                            results.push_back(Item::new(Val::Bool(dropped)));
                        },
                        Val::Obj(nref) => {
                            // cleans up fields that reference this obj as well
                            results.push_back(Item::new(Val::Bool(graph.remove_node(nref, true))));
                        },
                        Val::Fn(dref) => {
                            results.push_back(Item::new(Val::Bool(graph.remove_data(dref, None))));
                        },
                        Val::Data(dref) => {
                            results.push_back(Item::new(Val::Bool(graph.remove_data(dref, None))));
                        },
                        _ => {}
                    }
                }
                if results.len() == 1 {
                    env.stack.push(Variable::from_item(results.pop_front().unwrap()));
                } else if results.len() > 1 {
                    env.stack.push(Variable::val(Val::List(Box::new(results))));
                }
            },
            Self::ShallowDrop(arg_count) => {
                let mut vars = Vec::new();
                for _ in 0..*arg_count {
                    vars.push(env.stack.pop().unwrap());
                }
                let mut results = Vector::default();
                for var in vars.into_iter().rev() {
                    match var.read().deref() {
                        Val::Str(path) => {
                            let mut context = None;
                            if path.starts_with(SELF_STR_KEYWORD.as_str()) || path.starts_with(SUPER_STR_KEYWORD.as_str()) {
                                context = Some(env.self_ptr());
                            }
                            let dropped = graph.drop_path(path.as_str(), context, true);
                            results.push_back(Item::new(Val::Bool(dropped)));
                        },
                        Val::Obj(nref) => {
                            // cleans up fields that reference this obj as well
                            results.push_back(Item::new(Val::Bool(graph.remove_node(nref, true))));
                        },
                        Val::Fn(dref) => {
                            results.push_back(Item::new(Val::Bool(graph.remove_data(dref, None))));
                        },
                        Val::Data(dref) => {
                            results.push_back(Item::new(Val::Bool(graph.remove_data(dref, None))));
                        },
                        _ => {}
                    }
                }
                if results.len() == 1 {
                    env.stack.push(Variable::from_item(results.pop_front().unwrap()));
                } else if results.len() > 1 {
                    env.stack.push(Variable::val(Val::List(Box::new(results))));
                }
            },

            Self::Parse => {
                // Std.parse("source", context = self, format = 'stof', profile = 'prod') -> bool
                if let Some(profile_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        if let Some(context_var) = env.stack.pop() {
                            if let Some(source_var) = env.stack.pop() {
                                let mut context = env.self_ptr();
                                match context_var.read().deref() {
                                    Val::Str(path) => {
                                        let mut ctx = None;
                                        if path.starts_with(SELF_STR_KEYWORD.as_str()) || path.starts_with(SUPER_STR_KEYWORD.as_str()) {
                                            ctx = Some(env.self_ptr());
                                        }
                                        if let Some(field_ref) = Field::field_from_path(graph, path.as_str(), ctx.clone()) {
                                            if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                                                if let Some(obj) = field.value.try_obj() {
                                                    context = obj;
                                                } else {
                                                    // Context was not an object
                                                    env.stack.push(Variable::val(Val::Bool(false)));
                                                    return Ok(None);
                                                }
                                            }
                                        } else if let Some(node) = SPath::node(&graph, path.as_str(), ctx) {
                                            context = node;
                                        } else {
                                            // context given, but not found (return false)
                                            env.stack.push(Variable::val(Val::Bool(false)));
                                            return Ok(None);
                                        }
                                    },
                                    Val::Obj(nref) => {
                                        context = nref.clone();
                                    },
                                    _ => {}
                                }
                                
                                let mut format = "stof".to_string();
                                match format_var.read().deref() {
                                    Val::Str(fmt) => {
                                        format = fmt.to_string();
                                    },
                                    Val::Void |
                                    Val::Null => {}, // keep as stof
                                    _ => {
                                        return Err(Error::StdParse("format must be a string content type or stof format identifier".to_string()));
                                    }
                                }

                                let profile = profile_var.read().to_string();
                                parse_source(graph, env, &format, &profile, source_var.read().deref(), context)?;
                                env.stack.push(Variable::val(Val::Bool(true)));
                                return Ok(None);
                            }
                        }
                    }
                }
                return Err(Error::StdParse("stack variables not found".to_string()));
            },
            Self::Blobify => {
                if let Some(context_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        let mut format = "json".to_string();
                        match format_var.read().deref() {
                            Val::Str(fmt) => {
                                format = fmt.to_string();
                            },
                            Val::Void |
                            Val::Null => {},
                            _ => {
                                return Err(Error::StdBlobify("format must be a string content type or format identifier and must be made available to the graph explicitely by each runtime".to_string()))
                            }
                        }

                        let mut ctx = None;
                        match context_var.read().deref() {
                            Val::Obj(nref) => {
                                ctx = Some(nref.clone());
                            },
                            Val::Void |
                            Val::Null => {},
                            _ => {
                                return Err(Error::StdBlobify("context must be an object".to_string()));
                            },
                        }

                        // formats with computed values call them first, in this process
                        graph.confined_export(&ctx)?;
                        if let Some(instructions) = computed::computed_export(env, graph, &format, ctx.clone(), true) {
                            return Ok(Some(instructions));
                        }
                        let bytes = graph.binary_export(&format, ctx)?;
                        env.stack.push(Variable::val(Val::Blob(bytes)));
                        return Ok(None);
                    }
                }
                return Err(Error::StdBlobify("blobify stack variables do not exist".to_string()));
            },
            Self::Stringify => {
                if let Some(context_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        let mut format = "json".to_string();
                        match format_var.read().deref() {
                            Val::Str(fmt) => {
                                format = fmt.to_string();
                            },
                            Val::Void |
                            Val::Null => {},
                            _ => {
                                return Err(Error::StdStringify("format must be a string content type or format identifier and must be made available to the graph explicitely by each runtime".to_string()))
                            }
                        }

                        let mut ctx = None;
                        match context_var.read().deref() {
                            Val::Obj(nref) => {
                                ctx = Some(nref.clone());
                            },
                            Val::Void |
                            Val::Null => {},
                            _ => {
                                return Err(Error::StdStringify("context must be an object".to_string()));
                            },
                        }

                        graph.confined_export(&ctx)?;
                        // formats with computed values call them first, in this process
                        if let Some(instructions) = computed::computed_export(env, graph, &format, ctx.clone(), false) {
                            return Ok(Some(instructions));
                        }
                        let src = graph.string_export(&format, ctx)?;
                        env.stack.push(Variable::val(Val::Str(src.into())));
                        return Ok(None);
                    }
                }
                return Err(Error::StdStringify("stringify stack variables do not exist".to_string()));
            },

            Self::HasFormat => {
                if let Some(format_var) = env.stack.pop() {
                    match format_var.read().deref() {
                        Val::Str(format) => {
                            let mut has = graph.get_format(format.as_str()).is_some();
                            if !has {
                                has = graph.get_format_by_content_type(format.as_str()).is_some();
                            }
                            env.stack.push(Variable::val(Val::Bool(has)));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                return Err(Error::StdHasFormat("format must be a string".into()));
            },
            Self::Formats => {
                let formats = graph.available_formats()
                    .into_iter()
                    .map(|fmt| Item::new(Val::Str(fmt.into())))
                    .collect::<OrdSet<Item>>();
                env.stack.push(Variable::val(Val::Set(formats)));
            },
            Self::FormatContentType => {
                if let Some(format_var) = env.stack.pop() {
                    match format_var.read().deref() {
                        Val::Str(format) => {
                            let mut has = graph.get_format(format.as_str());
                            if has.is_none() {
                                has = graph.get_format_by_content_type(format.as_str());
                            }
                            if let Some(fmt) = has {
                                env.stack.push(Variable::val(Val::Str(fmt.content_type().into())));
                            } else {
                                env.stack.push(Variable::val(Val::Null));
                            }
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                return Err(Error::StdFormatContentType("format must be a string".into()));
            },

            Self::HasLibFunc => {
                if let Some(func_var) = env.stack.pop() {
                    if let Some(lib_var) = env.stack.pop() {
                        match lib_var.read().deref() {
                            Val::Str(lib) => {
                                match func_var.read().deref() {
                                    Val::Str(funcname) => {
                                        if let Some(lib) = graph.libfuncs.get(lib.as_str()) {
                                            if let Some(_) = lib.get(funcname.as_str()) {
                                                env.stack.push(Variable::val(Val::Bool(true)));
                                            } else {
                                                env.stack.push(Variable::val(Val::Bool(false)));
                                            }
                                        } else {
                                            env.stack.push(Variable::val(Val::Bool(false)));
                                        }
                                    },
                                    Val::Null | Val::Void => {
                                        let has = graph.libfuncs.contains_key(lib.as_str());
                                        env.stack.push(Variable::val(Val::Bool(has)));
                                    },
                                    _ => {
                                        return Err(Error::StdHasLib("lib name and func name must both be a string".into()));
                                    }
                                }
                                return Ok(None);
                            },
                            _ => {}
                        }
                    }
                }
                return Err(Error::StdHasLib("lib name and optional func name must both be a string".into()));
            },
            Self::Libs => {
                let libs = graph.libfuncs.keys()
                    .into_iter()
                    .map(|fmt| Item::new(Val::Str(fmt.into())))
                    .collect::<OrdSet<Item>>();
                env.stack.push(Variable::val(Val::Set(libs)));
            },

            Self::ToJson => {
                let Some(var) = env.stack.pop() else { return Err(Error::StackError); };
                let value = json_plain(graph, var.get())?;
                let text = crate::model::formats::json::export::json_string(graph, value);
                env.stack.push(Variable::val(Val::Str(text.into())));
                return Ok(None);
            },
            Self::FromJson => {
                let Some(var) = env.stack.pop() else { return Err(Error::StackError); };
                let parsed = match var.read().deref() {
                    Val::Str(text) => serde_json::from_str::<serde_json::Value>(text),
                    Val::Blob(bytes) => serde_json::from_slice::<serde_json::Value>(bytes),
                    _ => return Err(Error::FuncArgsInfo("from_json takes text or a blob".into())),
                };
                match parsed {
                    Ok(value) => env.stack.push(Variable::val(crate::model::formats::json::import::json_value_to_val(value))),
                    Err(error) => return Err(Error::FuncArgsInfo(format!("from_json: {error}"))),
                }
                return Ok(None);
            },
            Self::Sha256 => {
                use sha2::{Digest, Sha256};
                let key = match env.stack.pop().map(|var| var.get()) {
                    None | Some(Val::Null) | Some(Val::Void) => None,
                    Some(Val::Str(key)) if key.contains("{{stof.secret:") => return Err(Error::FuncArgsInfo("sha256 can't read a key from Http::secret (Http signs requests with it: sign)".into())),
                    Some(Val::Str(key)) => Some(key.as_bytes().to_vec()),
                    Some(Val::Blob(key)) => Some(key.to_vec()),
                    Some(_) => return Err(Error::FuncArgsInfo("sha256's key is text or a blob".into())),
                };
                if let Some(var) = env.stack.pop() {
                    let hash: [u8; 32] = match (var.read().deref(), &key) {
                        (Val::Str(text), Some(key)) => crate::model::seal::hmac_sha256(key, text.as_bytes()),
                        (Val::Blob(bytes), Some(key)) => crate::model::seal::hmac_sha256(key, bytes),
                        (Val::Str(text), None) => Sha256::digest(text.as_bytes()).into(),
                        (Val::Blob(bytes), None) => Sha256::digest(bytes).into(),
                        _ => return Err(Error::FuncArgsInfo("sha256 takes text or a blob".into())),
                    };
                    env.stack.push(Variable::val(Val::Str(crate::model::seal::hex(&hash).into())));
                    return Ok(None);
                }
                return Err(Error::StackError);
            },
            Self::NanoId => {
                if let Some(length_var) = env.stack.pop() {
                    match length_var.read().deref() {
                        Val::Num(num) => {
                            // one draw of random bytes at most (and at least one character)
                            let length = num.int();
                            if !(1..=4096).contains(&length) {
                                return Err(Error::FuncArgsInfo(format!("nanoid length must be from 1 to 4096 (got {length})")));
                            }
                            let size = length as usize;
                            env.stack.push(Variable::val(Val::Str(crate::model::random_string(size).into())));
                        },
                        _ => {}
                    }
                }
            },
            Self::Random => {
                // min and max (in that order on the stack: max on top)
                let max = env.stack.pop().ok_or(Error::StackError)?;
                let min = env.stack.pop().ok_or(Error::StackError)?;
                let (Val::Num(min), Val::Num(max)) = (min.read().deref().clone(), max.read().deref().clone()) else {
                    return Err(Error::FuncArgsInfo("random takes numbers (min, max)".into()));
                };
                let (min, max) = (min.float(None), max.float(None));
                if !(min.is_finite() && max.is_finite() && min <= max) {
                    return Err(Error::FuncArgsInfo(format!("random needs min <= max, both finite (got {min} and {max})")));
                }
                // 53 random bits from the OS's secure generator (through the id buffer): a float in [0, 1)
                let bits = u64::from_le_bytes(crate::model::random_bytes::<8>()) >> 11;
                let unit = bits as f64 / (1u64 << 53) as f64;
                env.stack.push(Variable::val(Val::Num(crate::runtime::Num::Float(min + unit * (max - min)))));
                return Ok(None);
            },
            Self::GraphId => {
                env.stack.push(Variable::val(Val::Str(graph.id.to_string().into())));
            },

            Self::Min(arg_count) => {
                let mut res = None;
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        let min_var = var.read().minimum(graph)?;
                        res = Some(match res {
                            Some(current) => Val::min_of(current, min_var, graph)?,
                            None => min_var,
                        });
                    }
                }
                if let Some(res) = res {
                    env.stack.push(Variable::val(res));
                } else {
                    env.stack.push(Variable::val(Val::Null));
                }
            },
            Self::Max(arg_count) => {
                let mut res = None;
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        let max_var = var.read().maximum(graph)?;
                        res = Some(match res {
                            Some(current) => Val::max_of(current, max_var, graph)?,
                            None => max_var,
                        });
                    }
                }
                if let Some(res) = res {
                    env.stack.push(Variable::val(res));
                } else {
                    env.stack.push(Variable::val(Val::Null));
                }
            },

            Self::Callstack => {
                let callstack = env.call_stack.iter()
                    .cloned()
                    .map(|id| Item::new(Val::Fn(id.into())))
                    .collect::<Vector<_>>();
                env.stack.push(Variable::val(Val::List(Box::new(callstack))));
            },
            Self::Trace(arg_count) => {
                let mut n = 10;
                let mut arg_count = *arg_count;
                if arg_count > 0 {
                    let last = env.stack.pop().unwrap();
                    let mut found = false;
                    {
                        let val = last.read();
                        match val.deref() {
                            Val::Num(num) => {
                                n = num.int() as usize;
                                found = true;
                                arg_count -= 1;
                            },
                            _ => {}
                        }
                    }
                    if !found {
                        env.stack.push(last);
                    }
                }

                let mut instructions = Instructions::default();
                instructions.push(Arc::new(StdIns::Pln(arg_count)));
                instructions.push(Arc::new(Base::CtrlTrace(n)));
                return Ok(Some(instructions));
            },
            Self::Peek(arg_count) => {
                let mut n = 10;
                let mut arg_count = *arg_count;
                if arg_count > 0 {
                    let last = env.stack.pop().unwrap();
                    let mut found = false;
                    {
                        let val = last.read();
                        match val.deref() {
                            Val::Num(num) => {
                                n = num.int() as usize;
                                found = true;
                                arg_count -= 1;
                            },
                            _ => {}
                        }
                    }
                    if !found {
                        env.stack.push(last);
                    }
                }

                let mut instructions = Instructions::default();
                instructions.push(Arc::new(StdIns::Pln(arg_count)));
                instructions.push(Arc::new(Base::CtrlPeek(n)));
                return Ok(Some(instructions));
            },
            Self::TraceStack => {
                if !graph.quiet { println!("{:?}", &env.stack); }
            },

            #[cfg(feature = "system")]
            Self::Env => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(var) => {
                            if let Ok(env_var) = std::env::var(var.as_str()) {
                                env.stack.push(Variable::val(Val::Str(env_var.into())));
                            } else {
                                env.stack.push(Variable::val(Val::Null));
                            }
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                return Err(Error::StdEnv);
            },
            #[cfg(feature = "system")]
            Self::SetEnv => {
                if let Some(value_var) = env.stack.pop() {
                    if let Some(key_var) = env.stack.pop() {
                        match key_var.read().deref() {
                            Val::Str(key) => {
                                match value_var.read().deref() {
                                    Val::Str(value) => {
                                        unsafe {
                                            std::env::set_var(key.as_str(), value.as_str());
                                        }
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {}
                        }
                    }
                }
                return Err(Error::StdSetEnv);
            },
            #[cfg(feature = "system")]
            Self::RemoveEnv => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(var) => {
                            unsafe {
                                std::env::remove_var(var.as_str());
                            }
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                return Err(Error::StdRemoveEnv);
            },
            #[cfg(feature = "system")]
            Self::EnvMap => {
                use imbl::OrdMap;
                let mut map = OrdMap::default();
                for (k, v) in std::env::vars() {
                    map.insert(Item::new(Val::Str(k.into())), Item::new(Val::Str(v.into())));
                }
                env.stack.push(Variable::val(Val::Map(map)));
                return Ok(None);
            },

            #[cfg(feature = "log")]
            Self::ErrorLog(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                log::error!("{}", output.join(sep));
            },
            #[cfg(feature = "log")]
            Self::WarnLog(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                log::warn!("{}", output.join(sep));
            },
            #[cfg(feature = "log")]
            Self::InfoLog(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                log::info!("{}", output.join(sep));
            },
            #[cfg(feature = "log")]
            Self::DebugLog(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                log::debug!("{}", output.join(sep));
            },
            #[cfg(feature = "log")]
            Self::TraceLog(arg_count) => {
                let mut values = Vec::new();
                for _ in 0..*arg_count {
                    if let Some(var) = env.stack.pop() {
                        values.push(var);
                    } else {
                        return Err(Error::StackError);
                    }
                }
                let mut output = Vec::new();
                let mut seen_str = false;
                for var in values.into_iter().rev() {
                    if !seen_str {
                        if var.gen_type() == Type::Str { seen_str = true; }
                    }
                    let out = var.read().print(&graph);
                    output.push(out);
                }
                let mut sep = "";
                if !seen_str { sep = ", " }
                log::trace!("{}", output.join(sep));
            },
        }
        Ok(None)
    }
}


#[cfg(feature = "system")]
/// Environment variable functions (env, set_env, remove_env, env_vars).
/// Not part of the default library: a host opts in with `Graph::allow_system()`.
pub fn insert_env_functions(graph: &mut Graph) {
    graph.insert_libfunc(std_env());
    graph.insert_libfunc(std_set_env());
    graph.insert_libfunc(std_remove_env());
    graph.insert_libfunc(std_env_vars());
}


/// The optional message an assert was called with (its last argument), or None for null.
fn assert_message(env: &mut ProcEnv, graph: &Graph) -> Option<String> {
    let var = env.stack.pop()?;
    let val = var.read();
    if val.empty() { return None; }
    Some(val.print(graph))
}

/// An assert's error text: the caller's message first when there is one, then what failed.
fn with_message(message: Option<String>, detail: String) -> String {
    match message {
        Some(message) => format!("{message}: {detail}"),
        None => detail,
    }
}

/// Parse source (text or a blob) into an object with a format and profile name, as Std.parse does (Std.import too).
/// Confined code parses only declarations: an import would read files (with allow_system), and #[init] functions and
/// field expressions would run. Nor does it parse whole graphs or packages: bstf adds its types to the document, and
/// pkg unpacks to the file system.
pub(crate) fn parse_source(graph: &mut Graph, env: &ProcEnv, format: &str, profile: &str, source: &Val, context: crate::model::NodeRef) -> Result<(), Error> {
    if !graph.confined.is_empty() {
        let fmt = graph.get_format(format).or_else(|| graph.get_format_by_content_type(format));
        if fmt.is_some_and(|fmt| fmt.identifiers().iter().any(|id| id == "bstf" || id == "pkg")) {
            return Err(Error::Sealed(format!("this sealed part can't parse {format}")));
        }
    }
    let profile = if !graph.confined.is_empty() { Profile::untrusted() } else { match profile {
        "test" => Profile::test(),
        "prod" => Profile::prod(),
        "prod_docs" => Profile::docs(false),
        "untrusted" => Profile::untrusted(),
        "docs" => Profile::docs(true),
        _ => Profile::default(),
    } };
    match source {
        Val::Str(src) => {
            memory::check_elements(env.max_memory, src.len(), memory::PARSE_COST)?;
            graph.string_import(format, src.as_str(), Some(context), &profile)
        },
        Val::Blob(bytes) => {
            memory::check_elements(env.max_memory, bytes.len(), memory::PARSE_COST)?;
            graph.binary_import(format, bytes.clone(), Some(context), &profile)
        },
        _ => Err(Error::StdParse("parse source data must be a string or blob".to_string())),
    }
}
