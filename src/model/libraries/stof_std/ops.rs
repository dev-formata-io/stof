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

use std::sync::Arc;
use crate::{model::{stof_std::{StdIns, BLOBIFY, CALLSTACK, FORMATS, FORMAT_CONTENT_TYPE, GRAPH_ID, HAS_FORMAT, HAS_LIB_FUNC, LIBS, NANO_ID, PARSE, RANDOM, STD_LIB, STRINGIFY}, LibFunc, Param}, runtime::{instruction::Instructions, instructions::Base, Num, NumT, Type, Val}};

#[cfg(feature = "system")]
use crate::model::stof_std::{ENV, SET_ENV, REMOVE_ENV, ENV_MAP};


#[inline(always)]
/// Parse.
pub fn std_parse() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "parse".into(),
        is_async: false,
        docs: r#"# Std::parse(source: str | blob, context: str | obj = self, format: str = "stof", profile: str = "prod") -> bool
Parse data into this document/graph at the given location (default context is the calling object), using the given format (default is Stof). Formats are extensible and replaceable in Stof, so use whichever formats you have loaded (json, stof, images, pdfs, docx, etc.).

Profiles: "prod" (the default; #[test]s left out), "test", "docs", "prod_docs", and "untrusted": Stof source from somewhere else, declarations only. Nothing runs while it's parsed (field and attribute values must be literals; no #[init], #[main], or #[dropped] functions), it imports nothing, and it declares no #[type]s, roots, or binary data. Until it's sealed, its functions run confined to nothing (their own object, no libraries, no network, no gates) and document scans (`funcs()`) skip them; its seal then decides what they reach. Parse it into a fresh object (drop it if the parse fails), then seal that object confined before calling anything in it. Confined code's own parse is always "untrusted", and can't parse "bstf" or "pkg".
```rust
parse("fn hello() -> str { \"hello\" }");
assert_eq(self.hello(), "hello"); // can now call it

using tool = new {};
parse(source_from_elsewhere, tool, 'stof', 'untrusted');
seal(tool, removable = true, reads = [], hosts = ['api.example.com'], libs = ['Std', 'Str', 'Http'], time = 2s);
```
"#.into(),
        params: crate::params![
            Param { name: "source".into(), param_type: Type::Void, default: None, },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), }, // default is stof
            Param { name: "profile".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Str("prod".into())))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(PARSE.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Stringify.
pub fn std_stringify() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "stringify".into(),
        is_async: false,
        docs: r#"# Std::stringify(format: str = "json", context: obj = null) -> str
Use a loaded format to export a string from the given context (or entire graph/document). The default format is json, and the standard implementation only exports object fields. Export results will vary depending on the format, some support more than others (it is up to the format implementation to decide how it exports data). You can always create your own to use.
```rust
const object = new { x: 3.14km, y: 42.5m };
assert_eq(stringify("json", object), "{\"x\":3.14,\"y\":42.5}"); // lossy as json doesn't have a units concept
```

Some formats call functions for their values first (computed values), like `#[attr]` and `#[text]` functions in the html and xml formats. They're called in this process, so async functions are awaited before the export is written.
```rust
// in the document:
// #[tag('p')] note: { #[attr('class')] kind: 'hint'; #[text] fn message() -> str { 'Saved' } }
assert_eq(stringify('html', self.note), '<p class="hint">Saved</p>');
```
"#.into(),
        params: crate::params![
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(STRINGIFY.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Blobify.
pub fn std_blobify() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "blobify".into(),
        is_async: false,
        docs: r#"# Std::blobify(format: str = "json", context: obj = null) -> blob
Use a loaded format to export a binary blob from the given context (or entire graph/document). The default format is json, and the standard implementation only exports object fields. Export results will vary depending on the format, some support more than others (it is up to the format implementation to decide how it exports data). You can always create your own to use.
```rust
const object = new { x: 3.14km, y: 42m };
const export = blobify("json", object); // json string like "stringify", but as a utf8 blob
assert(export.len() > 0);
```
"#.into(),
        params: crate::params![
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(BLOBIFY.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Has format?
pub fn std_has_format() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "format".into(),
        is_async: false,
        docs: r#"# Std::format(format: str) -> bool
Is the given format loaded/available to use?
```rust
assert(format("json"));
assert_not(format("step"));
```
"#.into(),
        params: crate::params![
            Param { name: "format".into(), param_type: Type::Str, default: None, },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(HAS_FORMAT.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Formats.
pub fn std_formats() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "formats".into(),
        is_async: false,
        docs: r#"# Std::formats() -> set
A set of all available formats, available to use with parse, stringify, and blobify.
```rust
const loaded = formats();
assert(loaded.contains("json"));
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(FORMATS.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Format content type.
pub fn std_format_content_type() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "format_content_type".into(),
        is_async: false,
        docs: r#"# Std::format_content_type(format: str) -> str
Returns the available format's content type (HTTP header value), or null if the format is not available. All formats are required to give a content type, even if it doesn't apply to that format.
```rust
assert_eq(format_content_type("json"), "application/json");
```
"#.into(),
        params: crate::params![
            Param { name: "format".into(), param_type: Type::Str, default: None, },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(FORMAT_CONTENT_TYPE.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Has lib?
pub fn std_has_lib() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "lib".into(),
        is_async: false,
        docs: r#"# Std::lib(lib: str, func?: str) -> bool
Is the given library (and optional function) loaded/available to use?
```rust
assert(lib("Std")); // standard library is loaded
assert_not(lib("Render")); // no "Render" library loaded

assert(lib("Num", "abs")); // Num::abs(..) lib function is available
```
"#.into(),
        params: crate::params![
            Param { name: "lib".into(), param_type: Type::Str, default: None, },
            Param { name: "func".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(HAS_LIB_FUNC.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Libs.
pub fn std_libs() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "libs".into(),
        is_async: false,
        docs: r#"# Std::libs() -> set
Set of all available libraries. This will most likely include standard libraries like Std, Fn, Set, List, etc.
```rust
assert(libs().superset({"Std", "Fn", "Num", "Set"}));
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(LIBS.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Nanoid
pub fn std_nanoid() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "nanoid".into(),
        is_async: false,
        docs: r#"# Std::nanoid(length: int = 21) -> str
Generate a URL safe random string ID, using the nanoid algorithm with a specified length (default is 21 characters, from 1 to 4096). Probability of a collision is very low, and inversely proportional to ID length.
```rust
assert_neq(nanoid(), nanoid(33));
```
"#.into(),
        params: crate::params![
            Param { name: "length".into(), param_type: Type::Num(NumT::Int), default: Some(Arc::new(Base::Literal(Val::Num(Num::Int(21))))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(NANO_ID.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// A random number.
pub fn std_random() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "random".into(),
        is_async: false,
        docs: r#"# Std::random(min: float = 0, max: float = 1) -> float
A random float from `min` (included) to `max` (not included), from the system's secure random generator (Ex. jitter for a retry's wait, or a sample). For a whole number, floor it.
```rust
const r = random();
assert(r >= 0 && r < 1);
const die = Num::floor(random(1, 7)) as int; // 1 to 6
assert(die >= 1 && die <= 6);
```
"#.into(),
        params: crate::params![
            Param { name: "min".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Num(Num::Float(0.))))), },
            Param { name: "max".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Num(Num::Float(1.))))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(RANDOM.clone());
            Ok(instructions)
        })
    }
}

/// SHA-256 of text or bytes.
pub fn std_sha256() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "sha256".into(),
        is_async: false,
        docs: r#"# Std::sha256(data: str | blob, key: str | blob = null) -> str
The SHA-256 of text (its UTF-8 bytes) or a blob, as lowercase hex: the same as any other SHA-256 of those bytes, so another system can check it (Ex. a hash a protocol sends). With a `key`, the HMAC-SHA256 instead (Ex. to check a webhook's signature). A key from `Http::secret` can't be read: Http signs requests with it (`sign`). For a part of the document (its logic and structure), use `digest`.
```rust
assert_eq(sha256('abc'), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
assert_eq(sha256('what do ya want for nothing?', 'Jefe'), '5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843');
```
"#.into(),
        params: crate::params![
            Param { name: "data".into(), param_type: Type::Union(imbl::vector![Type::Str, Type::Blob]), default: None, },
            Param { name: "key".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::Sha256));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// JSON text as a value.
pub fn std_from_json() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "from_json".into(),
        is_async: false,
        docs: r#"# Std::from_json(source: str | blob) -> unknown
JSON text as a plain value, without putting anything in the document: objects become maps (keys in order), arrays lists, and numbers, strings, booleans, and null their own values (a whole number is an int). Throws when the text isn't JSON. To parse JSON into an object instead (fields, types, and schemas apply), use `parse(source, obj, 'json')`.
```rust
const value = from_json('{"type": "text", "index": 0, "tags": ["a", "b"]}');
assert_eq(value.get('type'), 'text');
assert_eq(value.get('tags'), ['a', 'b']);
assert_eq(from_json('[1, 2.5, null]'), [1, 2.5, null]);
```
"#.into(),
        params: crate::params![
            Param { name: "source".into(), param_type: Type::Union(imbl::vector![Type::Str, Type::Blob]), default: None, },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::FromJson));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// To JSON.
pub fn std_to_json() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "to_json".into(),
        is_async: false,
        docs: r#"# Std::to_json(value: unknown) -> str
A value as compact JSON text, without putting anything in the document (the counterpart of from_json): maps and objects become JSON objects (an object's fields, keys in order; functions are left out), lists and sets arrays, and whole floats integers (JSON has one kind of number, and APIs read a whole number as an integer). Other functions are null. To write an object as its format exports it instead (Ex. #[noexport] fields left out), use `stringify('json', obj)`.
```rust
assert_eq(to_json({'type': 'text', 'tags': ['a', 'b']}), '{"tags":["a","b"],"type":"text"}');
assert_eq(to_json({'max_tokens': 100.0, 'temperature': 0.5}), '{"max_tokens":100,"temperature":0.5}');
assert_eq(to_json('text'), '"text"');
```
"#.into(),
        params: crate::params![
            Param { name: "value".into(), param_type: Type::Void, default: None, },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::ToJson));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Infinity.
pub fn std_inf() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "inf".into(),
        is_async: false,
        docs: r#"# Std::inf() -> float
Positive infinity (negate it for negative infinity). To check whether a number is infinite, use Num::inf(val) (Ex. val.inf()).
```rust
const limit = inf();
assert(limit > 1e308);
assert(-inf() < -1e308);
assert(limit.inf());
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(Base::Literal(Val::Num(Num::Float(f64::INFINITY)))));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// NaN (not a number).
pub fn std_nan() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "nan".into(),
        is_async: false,
        docs: r#"# Std::nan() -> float
Not a number (NaN). NaN never equals anything, including itself: check for it with Num::nan(val) (Ex. val.nan()).
```rust
const value = nan();
assert(value.nan());
assert_neq(value, value);
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(Base::Literal(Val::Num(Num::Float(f64::NAN)))));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Graph ID.
pub fn std_graph_id() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "graph_id".into(),
        is_async: false,
        docs: r#"# Std::graph_id() -> str
Return this graph's unique string ID.
```rust
assert(graph_id().len() > 10);
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(GRAPH_ID.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Max value library function.
pub fn std_max() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "max".into(),
        is_async: false,
        docs: r#"# Std::max(..) -> unknown
Return the maximum value of all given arguments. If an argument is a collection, the max value within the collection will be considered only.
```rust
assert_eq(max(1km, 2m, 3mm), 1km);
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::Max(arg_count)));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Min value library function.
pub fn std_min() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "min".into(),
        is_async: false,
        docs: r#"# Std::min(..) -> unknown
Return the minimum value of all given arguments. If an argument is a collection, the min value within the collection will be considered only.
```rust
assert_eq(min(1km, 2m, 3mm), 3mm);
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::Min(arg_count)));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Callstack.
pub fn std_callstack() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "callstack".into(),
        is_async: false,
        docs: r#"# Std::callstack() -> list
Return the current callstack as a list of function pointers (last function is 'this').
```rust
// inside a function call
for (const func in callstack()) {
    pln(func.obj().path(), ".", func.name());
}
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(CALLSTACK.clone());
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Trace.
pub fn std_trace() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "trace".into(),
        is_async: false,
        docs: r#"# Std::trace(..) -> void
Trace this location within your code execution. Will print out your arguments plus process debug information and the current instruction stack. If the last argument given is an integer value, that number of executed instruction stack instructions will be shown (very helpful for deeper debugging).
```rust
trace("Getting here"); // will print "Getting here", then output a trace of the current process info and last 10 executed instructions
trace(70); // last 70 executed instructions (most recent on bottom and numbered)
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::Trace(arg_count)));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Peek.
pub fn std_peek() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "peek".into(),
        is_async: false,
        docs: r#"# Std::peek(..) -> void
Trace this location within your code execution. Will print out your arguments plus process debug information and the next instructions on the instruction stack. If the last argument given is an integer value, that number of (future) instructions will be shown (very helpful for deeper debugging).
```rust
peek("Getting here"); // will print "Getting here", then output a trace of the current process info and next 10 instructions to be executed
peek(70); // next 70 instructions
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::Peek(arg_count)));
            Ok(instructions)
        })
    }
}

#[inline(always)]
/// Trace stack.
pub fn std_tracestack() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "dbg_tracestack".into(),
        is_async: false,
        docs: r#"# Std::dbg_tracestack() -> void
Print a snapshot of the current stack.
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(StdIns::TraceStack));
            Ok(instructions)
        })
    }
}

#[cfg(feature = "system")]
#[inline(always)]
/// Env var.
pub fn std_env() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "env".into(),
        is_async: false,
        docs: r#"# Std::env(var: str) -> str
Get an environment variable by name. Requires the "system" feature flag.
```rust
const var = env("HOST");
```
"#.into(),
        params: crate::params![
            Param { name: "var".into(), param_type: Type::Str, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(ENV.clone());
            Ok(instructions)
        })
    }
}

#[cfg(feature = "system")]
#[inline(always)]
/// Set env var.
pub fn std_set_env() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "set_env".into(),
        is_async: false,
        docs: r#"# Std::set_env(var: str, value: str) -> void
Set an environment variable by name with a value. Requires the "system" feature flag.
```rust
set_env("HOST", "localhost");
```
"#.into(),
        params: crate::params![
            Param { name: "var".into(), param_type: Type::Str, default: None },
            Param { name: "value".into(), param_type: Type::Str, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(SET_ENV.clone());
            Ok(instructions)
        })
    }
}

#[cfg(feature = "system")]
#[inline(always)]
/// Remove env var.
pub fn std_remove_env() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "remove_env".into(),
        is_async: false,
        docs: r#"# Std::remove_env(var: str) -> void
Remove an environment variable by name. Requires the "system" feature flag.
```rust
remove_env("HOST");
```
"#.into(),
        params: crate::params![
            Param { name: "var".into(), param_type: Type::Str, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(REMOVE_ENV.clone());
            Ok(instructions)
        })
    }
}

#[cfg(feature = "system")]
#[inline(always)]
/// Env vars.
pub fn std_env_vars() -> LibFunc {
    LibFunc {
        library: STD_LIB.clone(),
        name: "env_vars".into(),
        is_async: false,
        docs: r#"# Std::env_vars() -> map
Get a map of the current environment variables (str, str). Requires the "system" feature flag.
```rust
const vars: map = env_vars();
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(ENV_MAP.clone());
            Ok(instructions)
        })
    }
}
