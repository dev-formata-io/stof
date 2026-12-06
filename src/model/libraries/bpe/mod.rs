//
// Copyright 2026 Formata, Inc. All rights reserved.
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

//! Byte pair encoding (BPE): count and encode text with a vocabulary the host or a package loads at runtime. The
//! library carries no vocabularies and knows no models; it is the fast, native part of token counting.

pub mod core;

use std::{ops::Deref, sync::{Arc, OnceLock}};
use arcstr::{literal, ArcStr};
use bytes::Bytes;
use imbl::Vector;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, LibFunc, Param, SId, StofData}, runtime::{instruction::{Instruction, Instructions}, instructions::Base, memory, proc::ProcEnv, Error, Item, Num, Type, Val, Variable}};
use self::core::BpeCore;


/// Library name.
pub(self) const BPE_LIB: ArcStr = literal!("Bpe");


#[derive(Clone, Serialize, Deserialize)]
/// A BPE vocabulary (`Data<Bpe>`): the vocabulary as loaded and its split pattern. The ranks are built from them on
/// first use and shared between copies, so copying a `Data<Bpe>` (or the document) does not copy the tables.
pub struct Bpe {
    pub vocab: Bytes,
    pub pattern: String,

    #[serde(skip)]
    core: OnceLock<Result<Arc<BpeCore>, String>>,
}

#[typetag::serde(name = "Bpe")]
impl StofData for Bpe {}

impl std::fmt::Debug for Bpe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bpe").field("vocab", &format_args!("{} bytes", self.vocab.len())).field("pattern", &self.pattern).finish()
    }
}

impl Bpe {
    /// A vocabulary from its bytes and split pattern (checked now, so a bad vocabulary fails where it's loaded).
    pub fn new(vocab: Bytes, pattern: Option<String>) -> Result<Self, Error> {
        let pattern = pattern.unwrap_or_else(|| core::DEFAULT_PATTERN.to_string());
        let bpe = Self { vocab, pattern, core: OnceLock::new() };
        bpe.core()?;
        Ok(bpe)
    }

    /// The ranks and compiled pattern, built once.
    pub fn core(&self) -> Result<&Arc<BpeCore>, Error> {
        self.core.get_or_init(|| BpeCore::new(&self.vocab, &self.pattern).map(Arc::new))
            .as_ref().map_err(|error| Error::Custom(error.as_str().into()))
    }
}


pub fn insert_bpe_library(graph: &mut Graph) {
    // Bpe::from_blob(vocab: blob, pattern?: str, context: obj = self) -> Data<Bpe>
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "from_blob".into(),
        is_async: false,
        docs: r#"# Bpe::from_blob(vocab: blob, pattern?: str, context: obj = self) -> Data<Bpe>
Load a byte pair encoding vocabulary, kept on `context` as `Data<Bpe>`. `vocab` is a tiktoken file: one token per line, its bytes in base64 and its rank (Ex. `IQ== 0`). `pattern` splits text into pieces before merging (Rust regex syntax, plus the `\s+(?!\S)` whitespace rule OpenAI's patterns end with); it defaults to the `o200k_base` pattern. Stof ships no vocabularies: load the file your model needs (Ex. from the Limitr repo, or the host).

The ranks are built when the vocabulary loads and held in memory, packed (Ex. `o200k_base`, 200k tokens, is about 6 MB, plus the 3.6 MB file it keeps for `blob`), and freed when the last copy of this data is dropped: `drop(vocab)`, or drop the object it lives on. Load a vocabulary once and reuse it; copies share the tables. An export of the object (Ex. BSTF) carries the vocabulary file.
```rust
const vocab = Bpe::from_blob(fs.read('o200k_base.tiktoken'));
assert_eq(vocab.count('hello world'), 2);
```
"#.into(),
        params: crate::params![
            Param { name: "vocab".into(), param_type: Type::Blob, default: None, },
            Param { name: "pattern".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::FromBlob));
            Ok(instructions)
        })
    });

    // Bpe::blob(bpe: Data<Bpe>) -> blob
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "blob".into(),
        is_async: false,
        docs: r#"# Bpe::blob(bpe: Data<Bpe>) -> blob
The vocabulary file this was loaded from (tiktoken format), Ex. to store it or hand it to another document: `Bpe::from_blob(Bpe::blob(vocab), vocab.pattern())` loads the same vocabulary.
"#.into(),
        params: crate::params![
            Param { name: "bpe".into(), param_type: Type::Data(BPE_LIB.clone()), default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Blob));
            Ok(instructions)
        })
    });

    // Bpe::pattern(bpe: Data<Bpe>) -> str
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "pattern".into(),
        is_async: false,
        docs: r#"# Bpe::pattern(bpe: Data<Bpe>) -> str
The split pattern this vocabulary uses.
"#.into(),
        params: crate::params![
            Param { name: "bpe".into(), param_type: Type::Data(BPE_LIB.clone()), default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Pattern));
            Ok(instructions)
        })
    });

    // Bpe::count(bpe: Data<Bpe>, text: str | list) -> int
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "count".into(),
        is_async: false,
        docs: r#"# Bpe::count(bpe: Data<Bpe>, text: str | list) -> int
How many tokens `text` is with this vocabulary (a list counts each string in it and sums them). Special tokens (Ex. `<|endoftext|>`) count as ordinary text, the way a provider counts what a user sends. Faster than `encode(..).len()`: no list is made.
```rust
assert_eq(vocab.count(['hello', ' world']), 2);
```
"#.into(),
        params: crate::params![
            Param { name: "bpe".into(), param_type: Type::Data(BPE_LIB.clone()), default: None, },
            Param { name: "text".into(), param_type: Type::Void, default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Count));
            Ok(instructions)
        })
    });

    // Bpe::estimate(text: str | list, pattern?: str) -> int
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "estimate".into(),
        is_async: false,
        docs: r#"# Bpe::estimate(text: str | list, pattern?: str) -> int
An estimate of the tokens in `text` with no vocabulary at all: it splits the text the way a real count does (`pattern`, the `o200k_base` pattern by default), then estimates each piece from its length and kind. Tuned against `o200k_base`, it is within a few percent on code and prose (characters / 4 is off by about 10%). Use it when there's no vocabulary for a model (Ex. Claude's isn't public), and `count` when there is.
```rust
assert_eq(Bpe::estimate('hello world'), 2);
```
"#.into(),
        params: crate::params![
            Param { name: "text".into(), param_type: Type::Void, default: None, },
            Param { name: "pattern".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Estimate));
            Ok(instructions)
        })
    });

    // Bpe::encode(bpe: Data<Bpe>, text: str) -> list
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "encode".into(),
        is_async: false,
        docs: r#"# Bpe::encode(bpe: Data<Bpe>, text: str) -> list
The token ids (ranks) for `text`. Throws if a piece has bytes the vocabulary can't spell (vocabularies with every single byte, like OpenAI's, always can).
"#.into(),
        params: crate::params![
            Param { name: "bpe".into(), param_type: Type::Data(BPE_LIB.clone()), default: None, },
            Param { name: "text".into(), param_type: Type::Str, default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Encode));
            Ok(instructions)
        })
    });

    // Bpe::decode(bpe: Data<Bpe>, tokens: list) -> str
    graph.insert_libfunc(LibFunc {
        library: BPE_LIB.clone(),
        name: "decode".into(),
        is_async: false,
        docs: r#"# Bpe::decode(bpe: Data<Bpe>, tokens: list) -> str
The text for a list of token ids (bytes that aren't valid UTF-8 on their own, Ex. half a character, become U+FFFD). Throws on an id the vocabulary doesn't have.
"#.into(),
        params: crate::params![
            Param { name: "bpe".into(), param_type: Type::Data(BPE_LIB.clone()), default: None, },
            Param { name: "tokens".into(), param_type: Type::Void, default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(BpeIns::Decode));
            Ok(instructions)
        })
    });
}


/// The vocabulary a value holds (a `Data<Bpe>`).
fn bpe_core(graph: &Graph, var: &Variable, func: &str) -> Result<Arc<BpeCore>, Error> {
    if let Some(dref) = var.try_data_or_func() {
        if let Some(bpe) = graph.get_stof_data::<Bpe>(&dref) {
            return bpe.core().cloned();
        }
    }
    Err(Error::Custom(format!("Bpe.{func}: expected a Data<Bpe> (from Bpe::from_blob)").into()))
}

fn bpe_error(func: &str) -> Error {
    Error::Custom(format!("Bpe.{func}: expected a Data<Bpe> (from Bpe::from_blob)").into())
}


#[derive(Debug, Clone, Serialize, Deserialize)]
enum BpeIns {
    FromBlob,
    Blob,
    Pattern,
    Count,
    Estimate,
    Encode,
    Decode,
}
#[typetag::serde(name = "BpeIns")]
impl Instruction for BpeIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            Self::FromBlob => {
                let mut context = env.self_ptr();
                if let Some(var) = env.stack.pop() {
                    if let Some(ctx) = var.try_obj() { context = ctx; }
                }
                let pattern = match env.stack.pop() {
                    Some(var) => match var.read().deref() {
                        Val::Str(pattern) => Some(pattern.to_string()),
                        Val::Null | Val::Void => None,
                        _ => return Err(Error::Custom("Bpe::from_blob: the pattern is a string".into())),
                    },
                    None => None,
                };
                let vocab = match env.stack.pop() {
                    Some(var) => match var.read().deref() {
                        Val::Blob(vocab) => vocab.clone(),
                        _ => return Err(Error::Custom("Bpe::from_blob: the vocabulary is a blob (a tiktoken file)".into())),
                    },
                    None => return Err(Error::Custom("Bpe::from_blob: the vocabulary is a blob (a tiktoken file)".into())),
                };
                let bpe = Bpe::new(vocab, pattern)?;
                let name = SId::default();
                let id = name.clone();
                if let Some(dref) = graph.insert_stof_data(&context, name, Box::new(bpe), Some(id)) {
                    env.stack.push(Variable::val(Val::Data(dref)));
                    return Ok(None);
                }
                Err(Error::Custom("Bpe::from_blob: could not add the vocabulary to the document".into()))
            },
            Self::Blob => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_data_or_func() {
                        if let Some(bpe) = graph.get_stof_data::<Bpe>(&dref) {
                            env.stack.push(Variable::val(Val::Blob(bpe.vocab.clone())));
                            return Ok(None);
                        }
                    }
                }
                Err(bpe_error("blob"))
            },
            Self::Pattern => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_data_or_func() {
                        if let Some(bpe) = graph.get_stof_data::<Bpe>(&dref) {
                            env.stack.push(Variable::val(Val::Str(bpe.pattern.as_str().into())));
                            return Ok(None);
                        }
                    }
                }
                Err(bpe_error("pattern"))
            },
            Self::Count => {
                let Some(text) = env.stack.pop() else { return Err(bpe_error("count")) };
                let Some(var) = env.stack.pop() else { return Err(bpe_error("count")) };
                let core = bpe_core(graph, &var, "count")?;
                let count = match text.read().deref() {
                    Val::Str(text) => core.count(text),
                    Val::List(list) => {
                        let mut count = 0;
                        for item in list.iter() {
                            match item.read().deref() {
                                Val::Str(text) => count += core.count(text),
                                _ => return Err(Error::Custom("Bpe::count: a list of text holds only strings".into())),
                            }
                        }
                        count
                    },
                    _ => return Err(Error::Custom("Bpe::count: text is a string or a list of strings".into())),
                };
                env.stack.push(Variable::val(Val::Num(Num::Int(count as i64))));
                Ok(None)
            },
            Self::Estimate => {
                let pattern = match env.stack.pop() {
                    Some(var) => match var.read().deref() {
                        Val::Str(pattern) => Some(pattern.to_string()),
                        Val::Null | Val::Void => None,
                        _ => return Err(Error::Custom("Bpe::estimate: the pattern is a string".into())),
                    },
                    None => None,
                };
                let Some(text) = env.stack.pop() else { return Err(Error::Custom("Bpe::estimate: text is a string or a list of strings".into())) };
                let custom;
                let split = match pattern {
                    Some(pattern) => { custom = core::Split::new(&pattern).map_err(|error| Error::Custom(format!("Bpe::estimate: {error}").into()))?; &custom },
                    None => core::default_split().as_ref().map_err(|error| Error::Custom(error.as_str().into()))?,
                };
                let count = match text.read().deref() {
                    Val::Str(text) => core::estimate(split, text),
                    Val::List(list) => {
                        let mut count = 0;
                        for item in list.iter() {
                            match item.read().deref() {
                                Val::Str(text) => count += core::estimate(split, text),
                                _ => return Err(Error::Custom("Bpe::estimate: a list of text holds only strings".into())),
                            }
                        }
                        count
                    },
                    _ => return Err(Error::Custom("Bpe::estimate: text is a string or a list of strings".into())),
                };
                env.stack.push(Variable::val(Val::Num(Num::Int(count as i64))));
                Ok(None)
            },
            Self::Encode => {
                let Some(text) = env.stack.pop() else { return Err(bpe_error("encode")) };
                let Some(var) = env.stack.pop() else { return Err(bpe_error("encode")) };
                let core = bpe_core(graph, &var, "encode")?;
                let tokens = match text.read().deref() {
                    Val::Str(text) => core.encode(text).map_err(|error| Error::Custom(format!("Bpe::encode: {error}").into()))?,
                    _ => return Err(Error::Custom("Bpe::encode: text is a string".into())),
                };
                memory::check_elements(env.max_memory, tokens.len(), memory::ELEMENT_COST)?;
                let list = tokens.into_iter().map(|rank| Item::new(Val::Num(Num::Int(rank as i64)))).collect::<Vector<Item>>();
                env.stack.push(Variable::val(Val::List(Box::new(list))));
                Ok(None)
            },
            Self::Decode => {
                let Some(tokens) = env.stack.pop() else { return Err(bpe_error("decode")) };
                let Some(var) = env.stack.pop() else { return Err(bpe_error("decode")) };
                let core = bpe_core(graph, &var, "decode")?;
                let mut ranks = Vec::new();
                match tokens.read().deref() {
                    Val::List(list) => {
                        for item in list.iter() {
                            match item.read().deref() {
                                Val::Num(num) if num.int() >= 0 && num.int() <= u32::MAX as i64 => ranks.push(num.int() as u32),
                                _ => return Err(Error::Custom("Bpe::decode: tokens are a list of token ids (ints)".into())),
                            }
                        }
                    },
                    _ => return Err(Error::Custom("Bpe::decode: tokens are a list of token ids (ints)".into())),
                }
                let text = core.decode(&ranks).map_err(|error| Error::Custom(format!("Bpe::decode: {error}").into()))?;
                env.stack.push(Variable::val(Val::Str(text.into())));
                Ok(None)
            },
        }
    }
}
