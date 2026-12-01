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

//! List functions that call a function for each item: map, filter, and any with a predicate.
//! Each call runs in the calling process (one call per item, in order), so a function can do anything a normal call
//! can: an error fails the list function, and an async function's result is its promise (await the list of them).

use crate::runtime::Item;
use std::{ops::Deref, sync::Arc};
use imbl::{vector, Vector};
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, LibFunc, Param}, runtime::{Error, Type, Val, Variable, instruction::{Instruction, Instructions}, instructions::{Base, call::FuncCall, empty::ValueIns}, proc::ProcEnv}};
use super::LIST_LIB;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Each {
    Map,
    Filter,
    Any,
}

pub fn list_any() -> LibFunc {
    LibFunc {
        library: LIST_LIB.clone(),
        name: "any".into(),
        is_async: false,
        docs: r#"# List::any(array: list, func?: fn) -> bool
Does this list contain any values? With a function: does it return true (truthy) for any value?
```rust
const array = [1, 2, 3];
assert(array.any());
assert(array.any((x: int): bool => x > 2));
assert_not(array.any((x: int): bool => x > 3));
```"#.into(),
        params: crate::params![
            Param { name: "list".into(), param_type: Type::List, default: None },
            Param { name: "func".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(CallEach { each: Each::Any }));
            Ok(instructions)
        }),
    }
}

pub fn list_map() -> LibFunc {
    each_lib("map", Each::Map, r#"# List::map(array: list, func: fn) -> list
A new list with the result of calling the function for each value, in order.
```rust
const array = [1, 2, 3];
assert_eq(array.map((x: int): int => x * 2), [2, 4, 6]);
```"#)
}

pub fn list_filter() -> LibFunc {
    each_lib("filter", Each::Filter, r#"# List::filter(array: list, func: fn) -> list
A new list with the values the function returns true for (truthy), in order.
```rust
const array = [1, 2, 3, 4];
assert_eq(array.filter((x: int): bool => x % 2 == 0), [2, 4]);
```"#)
}

fn each_lib(name: &str, each: Each, docs: &str) -> LibFunc {
    LibFunc {
        library: LIST_LIB.clone(),
        name: name.into(),
        is_async: false,
        docs: docs.into(),
        params: crate::params![
            Param { name: "list".into(), param_type: Type::List, default: None },
            Param { name: "func".into(), param_type: Type::Fn, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(CallEach { each }));
            Ok(instructions)
        }),
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Pops a function (or null, for any) and a list, then calls the function for each item.
pub struct CallEach {
    pub each: Each,
}
#[typetag::serde(name = "ListCallEach")]
impl Instruction for CallEach {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let fail = || match self.each {
            Each::Map => Error::ListMap,
            Each::Filter => Error::ListFilter,
            Each::Any => Error::ListAny,
        };
        let Some(func_var) = env.stack.pop().map(Variable::resolved) else { return Err(fail()); };
        let Some(list_var) = env.stack.pop().map(Variable::resolved) else { return Err(fail()); };
        let items = match list_var.read().deref() {
            Val::List(items) => items.clone(),
            _ => return Err(fail()),
        };
        let func = match func_var.read().deref() {
            Val::Fn(dref) => dref.clone(),
            Val::Null | Val::Void if self.each == Each::Any => {
                // any() without a function: does the list have values?
                env.stack.push(Variable::val(Val::Bool(!items.is_empty())));
                return Ok(None);
            },
            _ => return Err(fail()),
        };

        // the result builds up on the stack as each call returns (one value there, not one per item: a long list
        // would pass the stack's limit), starting from nothing found yet
        env.stack.push(Variable::val(match self.each {
            Each::Map | Each::Filter => Val::List(Box::new(Vector::new())),
            Each::Any => Val::Bool(false),
        }));
        let mut instructions = Instructions::default();
        for item in items.iter() {
            instructions.push(Arc::new(ValueIns { ins: Arc::new(FuncCall {
                func: Some(func.clone()),
                search: None,
                stack: false,
                as_ref: false,
                cnull: false,
                args: vector![Arc::new(Base::Variable(Variable::from_item(item.clone()))) as Arc<dyn Instruction>],
                oself: None,
                site: Default::default(),
            }) }));
            instructions.push(Arc::new(CollectEach { each: self.each, item: item.clone() }));
        }
        Ok(Some(instructions))
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Adds one call's result (on top of the stack) to the list function's result under it: the value (map), the item
/// it was called with when the result is truthy (filter), or whether any result was truthy (any).
/// Only created while running, so the item isn't serialized.
pub struct CollectEach {
    pub each: Each,
    #[serde(skip, default = "no_item")]
    pub item: Item,
}
fn no_item() -> Item { Item::new(Val::Null) }
#[typetag::serde(name = "ListCollectEach")]
impl Instruction for CollectEach {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let fail = || match self.each { Each::Map => Error::ListMap, Each::Filter => Error::ListFilter, Each::Any => Error::ListAny };
        let Some(res) = env.stack.pop().map(Variable::resolved) else { return Err(fail()); };
        let Some(acc) = env.stack.last_mut() else { return Err(fail()); };
        let mut acc = acc.write();
        match (self.each, &mut *acc) {
            (Each::Map, Val::List(results)) => results.push_back(Item::new(res.read().deref().clone())),
            (Each::Filter, Val::List(results)) => if res.truthy() { results.push_back(Item::from(self.item.clone())); },
            (Each::Any, Val::Bool(any)) => if res.truthy() { *any = true; },
            _ => return Err(fail()),
        }
        Ok(None)
    }
}


#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use imbl::Vector;
    use crate::{model::{Func, Graph, Profile}, runtime::{Item, Num, Val, instruction::Instructions, instructions::Base, proc::{ProcEnv, ProcRes}}};
    use super::{CallEach, Each};

    /// Runs `each` with `func` (a function in the document) over 0..len on a process whose stack holds at most 64
    /// values, and returns what's left on its stack.
    fn run(each: Each, func: &str, len: i64) -> Vec<Val> {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            fn double(x: int) -> int x * 2
            fn even(x: int) -> bool x % 2 == 0
            fn last(x: int) -> bool x == 199
        "#, None, Profile::default()).unwrap();
        let root = graph.ensure_main_root();
        let func = Func::func_from_path(&graph, func, Some(root.clone())).expect("function");
        let items: Vector<Item> = (0..len).map(|i| Item::new(Val::Num(Num::Int(i)))).collect();

        let mut instructions = Instructions::default();
        instructions.push(Arc::new(Base::Literal(Val::List(Box::new(items)))));
        instructions.push(Arc::new(Base::Literal(Val::Fn(func.into()))));
        instructions.push(Arc::new(CallEach { each }));
        let mut env = ProcEnv::default();
        env.max_stack_size = 64;
        env.self_stack.push(root);
        loop {
            match instructions.exec(&mut env, &mut graph, 0).expect("runs within the stack limit") {
                ProcRes::More => continue,
                _ => break,
            }
        }
        env.stack.iter().map(|var| var.get()).collect()
    }

    #[test]
    /// map, filter, and any over more items than the stack holds: each result goes into the list function's result as
    /// its call returns (before, every result waited on the stack, and a long list overflowed it).
    fn longer_than_the_stack() {
        let mapped = run(Each::Map, "double", 200);
        let Some(Val::List(mapped)) = mapped.last() else { panic!("map leaves a list") };
        assert_eq!(mapped.len(), 200);
        assert_eq!(mapped[199].read().clone(), Val::Num(Num::Int(398)));

        let filtered = run(Each::Filter, "even", 200);
        let Some(Val::List(filtered)) = filtered.last() else { panic!("filter leaves a list") };
        assert_eq!(filtered.len(), 100);
        assert_eq!(filtered[1].read().clone(), Val::Num(Num::Int(2)));

        assert_eq!(run(Each::Any, "last", 200).last(), Some(&Val::Bool(true)));
        assert_eq!(run(Each::Any, "last", 100).last(), Some(&Val::Bool(false)));
    }
}
