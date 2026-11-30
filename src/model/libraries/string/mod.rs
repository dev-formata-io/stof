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

use std::{ops::{Deref, DerefMut}, sync::Arc};
use arcstr::{literal, ArcStr};
use imbl::{Vector, vector};
use lazy_static::lazy_static;
use regex::Regex;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, string::ops::{str_at, str_contains, str_ends_with, str_find_matches, str_first, str_index_of, str_last, str_len, str_lower, str_matches, str_push, str_replace, str_split, str_starts_with, str_substr, str_trim, str_trim_end, str_trim_start, str_upper, str_chars, str_char_len, str_char_at, str_char_index_of, str_char_substring}}, runtime::{Error, Num, Val, ValRef, Variable, instruction::{Instruction, Instructions}, memory, proc::ProcEnv}};

mod ops;

/// Library name.
pub(self) const STR_LIB: ArcStr = literal!("Str");


/// Add the string library to a graph.
pub fn insert_string_lib(graph: &mut Graph) {
    graph.insert_libfunc(str_len());
    graph.insert_libfunc(str_at());
    graph.insert_libfunc(super::renamed(str_at(), "get", "# Str::get(val: str, index: int) -> str\nThe character at a byte index (`text[i]` calls this): the same as `at`, which a `for` loop calls.\n```rust\nassert_eq('hello'[1], 'e'); // Str::get('hello', 1)\n```"));
    graph.insert_libfunc(str_first());
    graph.insert_libfunc(str_last());
    graph.insert_libfunc(str_starts_with());
    graph.insert_libfunc(str_ends_with());
    graph.insert_libfunc(str_push());
    graph.insert_libfunc(str_contains());
    graph.insert_libfunc(str_index_of());
    graph.insert_libfunc(str_replace());
    graph.insert_libfunc(str_split());
    graph.insert_libfunc(str_upper());
    graph.insert_libfunc(str_lower());
    graph.insert_libfunc(str_trim());
    graph.insert_libfunc(str_trim_start());
    graph.insert_libfunc(str_trim_end());
    graph.insert_libfunc(str_substr());
    graph.insert_libfunc(str_matches());
    graph.insert_libfunc(str_find_matches());
    graph.insert_libfunc(str_chars());
    graph.insert_libfunc(str_char_len());
    graph.insert_libfunc(str_char_at());
    graph.insert_libfunc(str_char_index_of());
    graph.insert_libfunc(str_char_substring());
}


lazy_static! {
    pub(self) static ref LEN: Arc<dyn Instruction> = Arc::new(StrIns::Len);
    pub(self) static ref AT: Arc<dyn Instruction> = Arc::new(StrIns::At);
    pub(self) static ref FIRST: Arc<dyn Instruction> = Arc::new(StrIns::First);
    pub(self) static ref LAST: Arc<dyn Instruction> = Arc::new(StrIns::Last);
    pub(self) static ref STARTS_WITH: Arc<dyn Instruction> = Arc::new(StrIns::StartsWith);
    pub(self) static ref ENDS_WITH: Arc<dyn Instruction> = Arc::new(StrIns::EndsWith);
    pub(self) static ref PUSH: Arc<dyn Instruction> = Arc::new(StrIns::Push);
    pub(self) static ref CONTAINS: Arc<dyn Instruction> = Arc::new(StrIns::Contains);
    pub(self) static ref INDEX_OF: Arc<dyn Instruction> = Arc::new(StrIns::IndexOf);
    pub(self) static ref REPLACE: Arc<dyn Instruction> = Arc::new(StrIns::Replace);
    pub(self) static ref SPLIT: Arc<dyn Instruction> = Arc::new(StrIns::Split);
    pub(self) static ref UPPER: Arc<dyn Instruction> = Arc::new(StrIns::Upper);
    pub(self) static ref LOWER: Arc<dyn Instruction> = Arc::new(StrIns::Lower);
    pub(self) static ref TRIM: Arc<dyn Instruction> = Arc::new(StrIns::Trim);
    pub(self) static ref TRIM_START: Arc<dyn Instruction> = Arc::new(StrIns::TrimStart);
    pub(self) static ref TRIM_END: Arc<dyn Instruction> = Arc::new(StrIns::TrimEnd);
    pub(self) static ref SUBSTRING: Arc<dyn Instruction> = Arc::new(StrIns::Substring);
    pub(self) static ref IS_MATCH: Arc<dyn Instruction> = Arc::new(StrIns::IsMatch);
    pub(self) static ref FIND_ALL: Arc<dyn Instruction> = Arc::new(StrIns::FindAll);
    pub(self) static ref CHARS: Arc<dyn Instruction> = Arc::new(StrIns::Chars);
    pub(self) static ref CHAR_LEN: Arc<dyn Instruction> = Arc::new(StrIns::CharLen);
    pub(self) static ref CHAR_AT: Arc<dyn Instruction> = Arc::new(StrIns::CharAt);
    pub(self) static ref CHAR_INDEX_OF: Arc<dyn Instruction> = Arc::new(StrIns::CharIndexOf);
    pub(self) static ref CHAR_SUBSTRING: Arc<dyn Instruction> = Arc::new(StrIns::CharSubstring);
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// String instructions.
pub enum StrIns {
    Len,
    At,
    First,
    Last,
    StartsWith,
    EndsWith,
    Push,
    Contains,
    IndexOf,
    Replace,
    Split,
    Upper,
    Lower,
    Trim,
    TrimStart,
    TrimEnd,
    Substring,

    // REGEX
    IsMatch,
    FindAll,

    // by character (Unicode scalar values) instead of byte
    Chars,
    CharLen,
    CharAt,
    CharIndexOf,
    CharSubstring,
}
#[typetag::serde(name = "StrIns")]
impl Instruction for StrIns {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            Self::Len => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Num(Num::Int(str.len() as i64))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrLen)
            },
            Self::At => {
                if let Some(mut index_var) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        if let Some(num) = index_var.write().try_num() {
                            let mut index = num.int() as usize;
                            match var.read().deref() {
                                Val::Str(str) => {
                                    // byte offsets, like len and index_of; an offset inside a character gives that character
                                    if str.is_empty() {
                                        env.stack.push(Variable::val(Val::Str(literal!(""))));
                                        return Ok(None);
                                    }
                                    if index >= str.len() {
                                        index = str.len() - 1;
                                    }
                                    let start = floor_char_boundary(str, index);
                                    let char = str[start..].chars().next().unwrap_or(' ');
                                    env.stack.push(Variable::val(Val::Str(String::from(char).into())));
                                    return Ok(None);
                                },
                                _ => {}
                            }
                        }
                    }
                }
                Err(Error::StrAt)
            },
            Self::First => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            let char;
                            if str.len() < 1 {
                                char = ' ';
                            } else {
                                char = str.chars().next().unwrap_or(' ');
                            }
                            env.stack.push(Variable::val(Val::Str(String::from(char).into())));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrFirst)
            },
            Self::Last => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            let char;
                            if str.len() < 1 {
                                char = ' ';
                            } else {
                                char = str.chars().next_back().unwrap_or(' ');
                            }
                            env.stack.push(Variable::val(Val::Str(String::from(char).into())));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrLast)
            },
            Self::StartsWith => {
                if let Some(test_val) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match test_val.read().deref() {
                            Val::Str(test) => {
                                match var.read().deref() {
                                    Val::Str(str) => {
                                        let val = str.starts_with(test.as_str());
                                        env.stack.push(Variable::val(Val::Bool(val)));
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrStartsWith)
            },
            Self::EndsWith => {
                if let Some(test_val) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match test_val.read().deref() {
                            Val::Str(test) => {
                                match var.read().deref() {
                                    Val::Str(str) => {
                                        let val = str.ends_with(test.as_str());
                                        env.stack.push(Variable::val(Val::Bool(val)));
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrEndsWith)
            },
            Self::Push => {
                if let Some(to_push) = env.stack.pop() {
                    if let Some(mut var) = env.stack.pop() {
                        let mut push = false;
                        match to_push.read().deref() {
                            Val::Str(to_push) => {
                                match var.write().deref_mut() {
                                    Val::Str(val) => {
                                        *val = ArcStr::from(format!("{val}{to_push}"));
                                        push = true;
                                    },
                                    _ => {}
                                }
                            },
                            _ => {}
                        }
                        if push {
                            return Ok(None);
                        }
                    }
                }
                Err(Error::StrPush)
            },
            Self::Contains => {
                if let Some(test_val) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match test_val.read().deref() {
                            Val::Str(test) => {
                                match var.read().deref() {
                                    Val::Str(str) => {
                                        let val = str.contains(test.as_str());
                                        env.stack.push(Variable::val(Val::Bool(val)));
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrContains)
            },
            Self::IndexOf => {
                if let Some(test_val) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match test_val.read().deref() {
                            Val::Str(test) => {
                                match var.read().deref() {
                                    Val::Str(str) => {
                                        let val = str.find(test.as_str());
                                        if let Some(val) = val {
                                            env.stack.push(Variable::val(Val::Num(Num::Int(val as i64))));
                                        } else {
                                            env.stack.push(Variable::val(Val::Num(Num::Int(-1))));
                                        }
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrIndexOf)
            },
            Self::Replace => {
                if let Some(replace_var) = env.stack.pop() {
                    if let Some(find_var) = env.stack.pop() {
                        if let Some(var) = env.stack.pop() {
                            match replace_var.read().deref() {
                                Val::Str(replace_with) => {
                                    match find_var.read().deref() {
                                        Val::Str(find) => {
                                            match var.read().deref() {
                                                Val::Str(val) => {
                                                    if replace_with.len() > find.len() {
                                                        // the result can be many times the input: check its size first
                                                        let most = (val.len() / find.len().max(1) + 1).saturating_mul(replace_with.len()).saturating_add(val.len());
                                                        if env.max_memory.is_some_and(|max| most > max) {
                                                            let count = if find.is_empty() { val.chars().count() + 1 } else { val.matches(find.as_str()).count() };
                                                            memory::check_size(env.max_memory, count.saturating_mul(replace_with.len() - find.len()).saturating_add(val.len()))?;
                                                        }
                                                    }
                                                    let v = val.replace(find.as_str(), replace_with.as_str());
                                                    env.stack.push(Variable::val(Val::Str(ArcStr::from(v))));
                                                    return Ok(None);
                                                },
                                                _ => {}
                                            }
                                        },
                                        _ => {}
                                    }
                                },
                                _ => {},
                            }
                        }
                    }
                }
                Err(Error::StrReplace)
            },
            Self::Split => {
                if let Some(split_var) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match split_var.read().deref() {
                            Val::Str(split) => {
                                match var.read().deref() {
                                    Val::Str(str) => {
                                        // each piece is a list element: check how many there can be first
                                        let most = if split.is_empty() { str.len() + 2 } else { str.len() / split.len() + 1 };
                                        if env.max_memory.is_some_and(|max| most.saturating_mul(memory::ELEMENT_COST) > max) {
                                            let count = if split.is_empty() { str.chars().count() + 2 } else { str.matches(split.as_str()).count() + 1 };
                                            memory::check_elements(env.max_memory, count, memory::ELEMENT_COST)?;
                                        }
                                        let list = str.split(split.as_str())
                                            .map(|v| ValRef::new(Val::Str(ArcStr::from(v))))
                                            .collect::<Vector<ValRef<Val>>>();
                                        env.stack.push(Variable::val(Val::List(Box::new(list))));
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrSplit)
            },
            Self::Upper => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Str(ArcStr::from(str.to_uppercase()))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrUpper)
            },
            Self::Lower => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Str(ArcStr::from(str.to_lowercase()))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrLower)
            },
            Self::Trim => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Str(ArcStr::from(str.trim()))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrTrim)
            },
            Self::TrimStart => {
                if let Some(mut var) = env.stack.pop() {
                    match var.write().deref_mut() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Str(ArcStr::from(str.trim_start()))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrTrimStart)
            },
            Self::TrimEnd => {
                if let Some(var) = env.stack.pop() {
                    match var.read().deref() {
                        Val::Str(str) => {
                            env.stack.push(Variable::val(Val::Str(ArcStr::from(str.trim_end()))));
                            return Ok(None);
                        },
                        _ => {}
                    }
                }
                Err(Error::StrTrimEnd)
            },
            Self::Chars => {
                let text = pop_str(env, "chars")?;
                let count = text.chars().count();
                memory::check_elements(env.max_memory, count, memory::ELEMENT_COST)?;
                let list = text.chars().map(|c| ValRef::new(Val::Str(String::from(c).into()))).collect::<Vector<ValRef<Val>>>();
                env.stack.push(Variable::val(Val::List(Box::new(list))));
                Ok(None)
            },
            Self::CharLen => {
                let text = pop_str(env, "char_len")?;
                env.stack.push(Variable::val(Val::Num(Num::Int(text.chars().count() as i64))));
                Ok(None)
            },
            Self::CharAt => {
                let index = pop_int(env, "char_at")?;
                let text = pop_str(env, "char_at")?;
                let found = if index < 0 {
                    let back = index.unsigned_abs() as usize;
                    text.chars().rev().nth(back - 1)
                } else {
                    text.chars().nth(index as usize)
                };
                env.stack.push(Variable::val(Val::Str(found.map(|c| ArcStr::from(String::from(c))).unwrap_or_default())));
                Ok(None)
            },
            Self::CharIndexOf => {
                let seq = pop_str(env, "char_index_of")?;
                let text = pop_str(env, "char_index_of")?;
                let index = text.find(seq.as_str()).map(|byte| text[..byte].chars().count() as i64).unwrap_or(-1);
                env.stack.push(Variable::val(Val::Num(Num::Int(index))));
                Ok(None)
            },
            Self::CharSubstring => {
                let end = pop_int(env, "char_substring")?;
                let start = pop_int(env, "char_substring")?;
                let text = pop_str(env, "char_substring")?;
                // character indexes to byte offsets (one pass), then the same clamping as substring
                let count = text.chars().count();
                let start = start.clamp(0, count as i64) as usize;
                let end = if end < 0 { count } else { (end as usize).min(count) }.max(start);
                let offset = |chars: usize| text.char_indices().nth(chars).map(|(byte, _)| byte).unwrap_or(text.len());
                let (from, to) = (offset(start), offset(end));
                env.stack.push(Variable::val(Val::Str(ArcStr::from(&text[from..to]))));
                Ok(None)
            },
            Self::Substring => {
                if let Some(end_var) = env.stack.pop() {
                    if let Some(start_var) = env.stack.pop() {
                        if let Some(var) = env.stack.pop() {
                            match end_var.read().deref() {
                                Val::Num(end) => {
                                    match start_var.read().deref() {
                                        Val::Num(start) => {
                                            match var.read().deref() {
                                                Val::Str(val) => {
                                                    let start = start.int();
                                                    let end = end.int();

                                                    let start_u;
                                                    let end_u;
                                                    
                                                    if start < 0 { start_u = 0; }
                                                    else if start as usize > val.len() { start_u = val.len(); }
                                                    else { start_u = start as usize; }

                                                    if end < 0 { end_u = val.len(); }
                                                    else if end as usize > val.len() { end_u = val.len(); }
                                                    else if end < start { end_u = start_u; }
                                                    else { end_u = end as usize; }

                                                    // byte offsets inside a character move back to its start
                                                    let start_u = floor_char_boundary(val, start_u);
                                                    let end_u = floor_char_boundary(val, end_u).max(start_u);
                                                    let substr = val.substr(start_u..end_u);
                                                    env.stack.push(Variable::val(Val::Str(ArcStr::from(substr.as_str()))));
                                                    return Ok(None);
                                                },
                                                _ => {}
                                            }
                                        },
                                        _ => {}
                                    }
                                },
                                _ => {}
                            }
                        }
                    }
                }
                Err(Error::StrSubstring)
            },

            // Ex. "haystack".matches("regex") => Str.matches(haystack, regex)
            Self::IsMatch => {
                if let Some(matches_var) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match var.read().deref() {
                            Val::Str(val) => {
                                match matches_var.read().deref() {
                                    Val::Str(matches) => {
                                        if let Ok(regex) = Regex::new(&matches) {
                                            env.stack.push(Variable::val(Val::Bool(regex.is_match(&val))));
                                            return Ok(None);
                                        } else {
                                            return Err(Error::StrRegexFail);
                                        }
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }
                    }
                }
                Err(Error::StrIsMatch)
            },
            // "haystack".find_matches("regex") -> list
            // Str.find_matches(haystack, regex)
            Self::FindAll => {
                if let Some(regex) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        match var.read().deref() {
                            Val::Str(val) => {
                                match regex.read().deref() {
                                    Val::Str(regex) => {
                                        if let Ok(regex) = Regex::new(&regex) {
                                            let mut list = vector![];
                                            for re_match in regex.find_iter(&val) {
                                                let tup = vector![
                                                    ValRef::new(Val::Str(re_match.as_str().into())),
                                                    ValRef::new(Val::Num(Num::Int(re_match.start() as i64))),
                                                    ValRef::new(Val::Num(Num::Int(re_match.end() as i64))),
                                                ];
                                                list.push_back(ValRef::new(Val::Tup(Box::new(tup))));
                                            }
                                            env.stack.push(Variable::val(Val::List(Box::new(list))));
                                            return Ok(None);
                                        } else {
                                            return Err(Error::StrRegexFail);
                                        }
                                    },
                                    _ => {}
                                }
                            },
                            _ => {},
                        }   
                    }
                }
                Err(Error::StrFindAll)
            }
        }
    }
}


/// The nearest character boundary at or before a byte offset (an offset inside a multibyte character moves back to
/// its start), so slicing never splits a character.
fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) { offset -= 1; }
    offset
}


/// The string argument of a `char_` function (popped from the stack).
fn pop_str(env: &mut ProcEnv, name: &str) -> Result<ArcStr, Error> {
    if let Some(var) = env.stack.pop() {
        if let Val::Str(text) = var.read().deref() { return Ok(text.clone()); }
    }
    Err(Error::Custom(format!("Str.{name}: expected a string").into()))
}

/// An int argument of a `char_` function (popped from the stack).
fn pop_int(env: &mut ProcEnv, name: &str) -> Result<i64, Error> {
    if let Some(var) = env.stack.pop() {
        if let Val::Num(num) = var.read().deref() { return Ok(num.int()); }
    }
    Err(Error::Custom(format!("Str.{name}: expected an int index").into()))
}
