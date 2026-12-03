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
use crate::{model::{LibFunc, Param, function::BIND, libraries::function::{ATTRIBUTES, SET_ATTRIBUTE, REMOVE_ATTRIBUTE, DATA, FUNC_LIB, FuncIns, HAS_ATTR, ID, IS_ASYNC, NAME, OBJ, OBJS, PARAMS, RETURN_TYPE}}, runtime::{Type, Val, instruction::Instructions, instructions::Base}};


/// Id.
pub fn fn_id() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "id".into(),
        is_async: false,
        docs: r#"# Fn::id(func: fn) -> str
Get the data ID for this function (shorthand for "func.data().id()").
```rust
const func: fn = self.hi;
assert_eq(func.id(), func.data().id());
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(ID.clone());
            Ok(instructions)
        })
    }
}

/// Data.
pub fn fn_data() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "data".into(),
        is_async: false,
        docs: r#"# Fn::data(func: fn) -> data
Get the data pointer for this function.
```rust
const func: fn = self.hi;
assert(func.data().exists());
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(DATA.clone());
            Ok(instructions)
        })
    }
}

/// Bind.
pub fn fn_bind() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "bind".into(),
        is_async: false,
        docs: r#"# Fn::bind(func: fn, to: obj) -> bool
Bind a function to an object. This will remove the object from the nodes that currently reference it and place it on the "to" object.
```rust
const func = ():str => self.msg ?? 'dne';

const to = new { msg: 'hi' };
func.bind(to);

assert_eq(func(), 'hi');
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "to".into(), param_type: Type::Void, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(BIND.clone());
            Ok(instructions)
        })
    }
}

/// Name.
pub fn fn_name() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "name".into(),
        is_async: false,
        docs: r#"# Fn::name(func: fn) -> str
Get the name of this function.
```rust
const func: fn = self.hi; // fn hi() {}
assert_eq(func.name(), "hi");
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(NAME.clone());
            Ok(instructions)
        })
    }
}

/// Params.
pub fn fn_params() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "params".into(),
        is_async: false,
        docs: r#"# Fn::params(func: fn, detailed: bool = false) -> list
Get a list of expected parameters for this function (tuple containing the name and type). With `detailed`, each is a map instead: `name`, `type`, and `default` (whether the parameter has a default value, so a call can leave it out), Ex. to describe a function as a tool.
```rust
const func: fn = self.hi; // fn hi(a: int, b: str = 'x') {}
assert_eq(func.params(), [("a", "int"), ("b", "str")]);
assert_eq(func.params(true), [{'name': 'a', 'type': 'int', 'default': false}, {'name': 'b', 'type': 'str', 'default': true}]);
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "detailed".into(), param_type: Type::Bool, default: Some(Arc::new(Base::Literal(Val::Bool(false)))) }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(PARAMS.clone());
            Ok(instructions)
        })
    }
}

/// Return type.
pub fn fn_return_type() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "return_type".into(),
        is_async: false,
        docs: r#"# Fn::return_type(func: fn) -> str
Get the return type for the given function.
```rust
const func: fn = self.hi; // fn hi() -> int { 42 }
assert_eq(func.return_type(), "int");
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(RETURN_TYPE.clone());
            Ok(instructions)
        })
    }
}

/// Has attribute?
pub fn fn_has_attr() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "has_attribute".into(),
        is_async: false,
        docs: r#"# Fn::has_attribute(func: fn, name: str) -> bool
Returns true if the given function has an attribute with the given name.
```rust
const func: fn = self.hi; // #[hi] fn hi() {}
assert(func.has_attribute("hi"));
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "name".into(), param_type: Type::Str, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(HAS_ATTR.clone());
            Ok(instructions)
        })
    }
}

/// Attributes.
pub fn fn_attributes() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "attributes".into(),
        is_async: false,
        docs: r#"# Fn::attributes(func: fn) -> map
Get a map of attributes (name & value) that this function has, if any.
```rust
const func: fn = self.hi; // #[hi] fn hi() {}
assert_eq(func.attributes(), {"hi": null});
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(ATTRIBUTES.clone());
            Ok(instructions)
        })
    }
}

/// Set attribute.
pub fn fn_set_attribute() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "set_attribute".into(),
        is_async: false,
        docs: r#"# Fn::set_attribute(func: fn, name: str, value: unknown = null) -> bool
Set an attribute on this function (adding it, or replacing its value). A null value is an attribute with no value, like `#[main]`. Attributes are behavior (what runs by attribute, how a value is exported), so a sealed function's attributes can't change: that's an error.
```rust
const func: fn = self.notify;
func.set_attribute('on_order');
assert(func.has_attribute('on_order'));
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "name".into(), param_type: Type::Str, default: None },
            Param { name: "value".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(SET_ATTRIBUTE.clone());
            Ok(instructions)
        })
    }
}

/// Remove attribute.
pub fn fn_remove_attribute() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "remove_attribute".into(),
        is_async: false,
        docs: r#"# Fn::remove_attribute(func: fn, name: str) -> bool
Remove an attribute from this function. Returns true if it had the attribute. A sealed function's attributes can't change: that's an error.
```rust
const func: fn = self.notify; // #[on_order] fn notify() {}
assert(func.remove_attribute('on_order'));
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "name".into(), param_type: Type::Str, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(REMOVE_ATTRIBUTE.clone());
            Ok(instructions)
        })
    }
}

/// Obj.
pub fn fn_obj() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "obj".into(),
        is_async: false,
        docs: r#"# Fn::obj(func: fn) -> obj
Get the first object found that references this function.
```rust
const func: fn = self.hi;
assert_eq(func.obj(), self);
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(OBJ.clone());
            Ok(instructions)
        })
    }
}

/// Objs.
pub fn fn_objs() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "objs".into(),
        is_async: false,
        docs: r#"# Fn::objs(func: fn) -> list
Get a list of all objects that this function is attached to.
```rust
const func: fn = self.hi;
assert_eq(func.objs(), [self]);
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(OBJS.clone());
            Ok(instructions)
        })
    }
}

/// Is Async?
pub fn fn_is_async() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "is_async".into(),
        is_async: false,
        docs: r#"# Fn::is_async(func: fn) -> bool
Is this function async? This is just shorthand for checking if an "async" attribute exists (what makes a func async).
```rust
const func: fn = self.hi; // async fn hi() {}
assert(func.is_async());
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(IS_ASYNC.clone());
            Ok(instructions)
        })
    }
}

/// Call.
pub fn fn_call() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "call".into(),
        is_async: false,
        docs: r#"# Fn::call(func: fn, ..) -> unknown
Call this function, using any arguments given after the function itself (some library functions can take N arguments, this is one of them).
```rust
const func: fn = (name: str):str => "Hi, " + name;
assert_eq(func.call("Bob"), "Hi, Bob");
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
            // Unbounded parameters after the first function reference
        ],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(FuncIns::Call(arg_count)));
            Ok(instructions)
        })
    }
}

/// Expanded Call.
pub fn fn_exp_call() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "call_expanded".into(),
        is_async: false,
        docs: r#"# Fn::call_expanded(func: fn, ..) -> unknown
Call this function, using any arguments given after the function itself. However, if an argument is a collection (ex. list), expand the list values out as arguments themselves.
```rust
const func: fn = (name: str):str => "Hi, " + name;
assert_eq(func.call_expanded(["Bob"]), "Hi, Bob");
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None }
            // Unbounded parameters after the first function reference
        ],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(FuncIns::ExpandCall(arg_count)));
            Ok(instructions)
        })
    }
}


/// Call on an object.
pub fn fn_call_on() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "call_on".into(),
        is_async: false,
        docs: r#"# Fn::call_on(func: fn, on: obj, ..) -> unknown
Call this function with `self` as `on`, using any arguments given after the object. `on` must have the function: its own, or one from its type (its prototype, or theirs), the same as `on.name(..)` would call. That's how code that collects functions from objects (Ex. hooks or tools) calls a type's functions for each instance.
```rust
#[type]
Greeter: {
    str name: 'none'
    fn greet() -> str { `Hi, ${self.name}` }
}
fn check() {
    const ada = new Greeter { name: 'Ada' };
    const greet = ada.prototype().greet;
    assert_eq(greet.call_on(ada), 'Hi, Ada');
}
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "on".into(), param_type: Type::Void, default: None }
            // Unbounded parameters after the object
        ],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(FuncIns::CallOn(arg_count, false)));
            Ok(instructions)
        })
    }
}

/// Expanded call on an object.
pub fn fn_exp_call_on() -> LibFunc {
    LibFunc {
        library: FUNC_LIB.clone(),
        name: "call_expanded_on".into(),
        is_async: false,
        docs: r#"# Fn::call_expanded_on(func: fn, on: obj, ..) -> unknown
`Fn::call_on`, with collection arguments (Ex. a list) expanded into arguments, like `Fn::call_expanded`.
```rust
const ada = new Greeter { name: 'Ada' };
assert_eq(ada.prototype().greet.call_expanded_on(ada, []), 'Hi, Ada');
```"#.into(),
        params: crate::params![
            Param { name: "fn".into(), param_type: Type::Fn, default: None },
            Param { name: "on".into(), param_type: Type::Void, default: None }
            // Unbounded parameters after the object
        ],
        return_type: None,
        unbounded_args: true,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(FuncIns::CallOn(arg_count, true)));
            Ok(instructions)
        })
    }
}
