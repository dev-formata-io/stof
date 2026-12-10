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

use std::{ops::Deref, sync::{Arc, OnceLock}};
use arcstr::{literal, ArcStr};
use imbl::Vector;
use serde::{Deserialize, Serialize};
use crate::model::seal::ConfineIns;
use crate::{model::{DataRef, SPath, Param, ARROW_FUNC_ATTR, ASYNC_FUNC_ATTR, Field, Func, Graph, LibCall, NodeRef, PROTOTYPE_TYPE_ATTR, Prototype, SELF_STR_KEYWORD, SId, SUPER_STR_KEYWORD, UNSELF_FUNC_ATTR}, runtime::{Captured, Error, FnRef, Type, Val, ValRef, Variable, instruction::{flatten, Instruction, Instructions}, instructions::{func::ArrowScope, Base, CALL_RETURN_TAG, EXIT_CALL, POP_SELF, PUSH_FUNCTION_SCOPE, PUSH_SELF, PUSH_SYMBOL_SCOPE, PUSH_VAL_RET, PUSH_VOID_RET, SUSPEND, VALIDATE_FN_RET, YIELD}, proc::{CallRecord, ProcEnv}}};



/// A descriptive argument error, Ex. "missing argument 'units' for total(units: int)".
fn args_error(name: &str, params: &[Param], problem: String) -> Error {
    let signature = params.iter()
        .map(|param| {
            let optional = if param.default.is_some() { "?" } else { "" };
            let type_name = param.param_type.type_of();
            if type_name == "void" { format!("{}{optional}", param.name.as_ref()) } // untyped (library params)
            else { format!("{}{optional}: {type_name}", param.name.as_ref()) }
        })
        .collect::<Vec<_>>()
        .join(", ");
    Error::FuncArgsInfo(format!("{problem} for {name}({signature})"))
}

/// The argument problem once binding is done: missing (the first param without a value) or too many.
fn count_problem(given: usize, params: &[Param]) -> String {
    if given < params.len() {
        format!("missing argument '{}'", params[given].name.as_ref())
    } else {
        format!("too many arguments ({given} given, {} expected)", params.len())
    }
}

#[derive(Clone, Serialize, Deserialize)]
/// Call a function instruction (expr).
/// An expression will add this as the next instruction after a lookup to an internal function.
pub struct FuncCall {
    /// Specific function we are calling (a function value: an arrow's carries what it captured).
    pub func: Option<FnRef>,

    /// Optionally look up the function from a path in the graph.
    pub search: Option<ArcStr>,

    /// Look on the stack for the context of this call?
    /// Will pop a value from the stack to use it.
    /// Used when chaining stuff together Ex. `hello[15].my_func('hi').dude()`
    pub stack: bool,

    /// Is this function call by reference?
    pub as_ref: bool,

    /// To null (null check)?
    /// Means instead of a FuncDne, you'll get a null value.
    pub cnull: bool,
    
    /// Single instruction for each argument (think of it like an expr)!
    pub args: Vector<Arc<dyn Instruction>>,

    /// Override self for this function call?
    pub oself: Option<Arc<dyn Instruction>>,

    /// What every call from here shares, made on the first call (see CallSite). Never stored in documents.
    #[serde(skip)]
    pub site: OnceLock<Arc<CallSite>>,
}

#[derive(Debug, Default)]
/// What every call from one call site shares, worked out on its first call: nothing here depends on what a call finds
/// (its function, `self`, or values), only on the call as written, which never changes.
pub struct CallSite {
    /// Each argument's instructions flattened (see `instruction::flatten`), in the order written.
    pub args: Vec<Vec<Arc<dyn Instruction>>>,
    /// A method on a variable (Ex. `items.push_back`): the variable's name and the method's.
    pub var_method: Option<(ArcStr, SId)>,
}
impl std::fmt::Debug for StackArg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Ins(ins) => ins.fmt(f), Self::Var(var) => var.fmt(f) }
    }
}
impl std::fmt::Debug for FuncCall {
    /// What the call is (traces print it), without its cache of flattened arguments.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FuncCall")
            .field("func", &self.func)
            .field("search", &self.search)
            .field("stack", &self.stack)
            .field("as_ref", &self.as_ref)
            .field("cnull", &self.cnull)
            .field("args", &self.args)
            .field("oself", &self.oself)
            .finish()
    }
}
impl FuncCall {
    /// Each argument as it runs: its instructions flattened (a named argument's value), in the order written.
    fn flat_args(&self) -> Arc<CallSite> {
        self.site().clone()
    }

    /// What every call from here shares (see CallSite).
    fn site(&self) -> &Arc<CallSite> {
        self.site.get_or_init(|| {
            let args = self.args.iter().map(|arg| match arg.as_dyn_any().downcast_ref::<NamedArg>() {
                Some(named) => flatten([named.ins.clone()]),
                None => flatten([arg.clone()]),
            }).collect();
            let var_method = self.search.as_ref().filter(|_| !self.stack).and_then(|path| {
                let (first, method) = path.split_once('.')?;
                let plain = !method.contains('.') && !first.is_empty() && !first.contains(':') && !first.starts_with('<')
                    && first != SELF_STR_KEYWORD.as_str() && first != SUPER_STR_KEYWORD.as_str() && first != "this";
                plain.then(|| (ArcStr::from(first), SId::from(method)))
            });
            Arc::new(CallSite { args, var_method })
        })
    }

    /// Find function (Or library name & function).
    /// Uses search or the stack to find the function we are going to call if needed.
    pub(self) fn get_func_context(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallContext, Error> {
        if let Some(dref) = &self.func {
            return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func: dref.dref.clone(), captured: dref.captured.clone() });
        }
        if let Some(search) = &self.search {
            // remove all '?', because they may be present in the path (Ex. hello?.hi()); most paths have none
            if search.contains('?') {
                let path = search.replace('?', "");
                return self.search_func(&path, env, graph);
            }
            return self.search_func(search, env, graph);
        }
        Err(Error::FuncDne("No Func or Search".into()))
    }

    /// Search for a function to call using a path.
    /// If "stack" is set, pop the stack and use the result as a context or library name.
    fn search_func(&self, path: &str, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallContext, Error> {
        // Explicit library call (Lib::func): always the library, never an object or variable of that name
        if !self.stack && path.contains(':') {
            if let Some((lib, func)) = path.split_once("::") {
                let libname = ArcStr::from(lib);
                if graph.has_libfunc(&libname, func) {
                    return Ok(CallContext { lib: Some(libname), stack_arg: None, prototype_self: None, func: SId::from(func), captured: None });
                }
                return Err(Error::FuncDne(path.into()));
            }
        }

        // The most common shape, a method on a local variable that isn't an object (Ex. items.push_back(x)): the
        // variable's library, on its own value (as the path case below finds it, without splitting and joining it)
        if let Some((first, method)) = &self.site().var_method {
            if let Some(cell) = env.table.share(first) {
                let (is_obj, libname) = { let val = cell.read(); (val.try_obj().is_some(), val.lib_name(graph)) };
                if !is_obj {
                    return Ok(CallContext { lib: Some(libname), stack_arg: Some(StackArg::Var(Variable::refval(cell))), prototype_self: None, func: method.clone(), captured: None });
                }
            }
        }

        let mut split_path = path.split('.').collect::<Vec<_>>();

        // In this case, we have a chained value already on the stack that we are adding a call to
        if self.stack {
            if let Some(var) = env.stack.pop() {
                if split_path.len() > 1 {
                    // {val}.additional...function_call() case, where val is a stack variable and not in path
                    // In this case, val must be an object to continue the lookup
                    if let Some(obj) = var.try_obj() {
                        return self.object_search_split(&split_path, obj, env, graph);
                    }
                } else {
                    // {val}.function_call() case, where val is a stack variable and not in path
                    if let Some(obj) = var.try_obj() {
                        // Try finding a function with this name on the object before using the obj lib
                        if let Ok(res) = self.object_search(path, Some(obj), env, graph, false) {
                            return Ok(res);
                        }
                    }

                    // val is a func case {val}()
                    if split_path[0].len() < 1 {
                        if let Some(dref) = var.try_func() {
                            return Ok(CallContext { lib: None, prototype_self: None, func: dref.dref, captured: dref.captured, stack_arg: Some(StackArg::Var(var)) });
                        }
                    }

                    let libname = var.lib_name(&graph);
                    return Ok(CallContext { lib: Some(libname), stack_arg: Some(StackArg::Var(var)), prototype_self: None, func: SId::from(split_path[0]), captured: None });
                }
            }
            return Err(Error::FuncDne("Stack Search Failed".into()));
        }

        // In this case, we are calling into the standard library functions (or a variable function)
        if split_path.len() < 2 {
            let name = split_path[0];
            if let Some(var) = env.table.get(name) {
                if let Some(func) = var.try_func() {
                    // Calling directly into a variable function
                    return Ok(CallContext { lib: None, prototype_self: None, func: func.dref, captured: func.captured, stack_arg: None });
                }
            }
            if name == "this" && env.call_stack.len() > 0 {
                return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func: env.call_stack.last().unwrap().clone(), captured: None });
            }
            return Ok(CallContext { lib: Some(literal!("Std")), stack_arg: None, prototype_self: None, func: SId::from(split_path[0]), captured: None });
        }
        
        // In this case, we are searching for a generic path, using the symbol table, libraries, and graph
        let context;
        if split_path[0] == SELF_STR_KEYWORD.as_str() {
            context = ValRef::new(Val::Obj(env.self_ptr()));
            split_path.remove(0);
        } else if split_path[0] == SUPER_STR_KEYWORD.as_str() {
            if let Some(parent) = env.self_ptr().node_parent(&graph) {
                context = ValRef::new(Val::Obj(parent));
                split_path.remove(0);
            } else {
                context = ValRef::new(Val::Obj(env.self_ptr()));
            }
        } else if let Some(cell) = env.table.share(split_path[0]) {
            context = cell; // the variable's own value, so a library function can change it in place (Ex. s.push(x))
            split_path.remove(0);
        } else if split_path[0] == "this" && env.call_stack.len() > 0 {
            context = ValRef::new(Val::Fn(env.call_stack.last().unwrap().clone().into()));
            split_path.remove(0);
        } else {
            // Look for a function at the root of the graph before resorting to a library
            if let Ok(res) = self.object_search(path, None, env, graph, false) {
                return Ok(res);
            }

            // Only a valid libcall if the length is 2 and a library function exists
            if split_path.len() == 2 {
                let libname = ArcStr::from(split_path[0]);
                if graph.has_libfunc(&libname, split_path[1]) {
                    return Ok(CallContext { lib: Some(libname), stack_arg: None, prototype_self: None, func: SId::from(split_path[1]), captured: None });
                }
            }

            // Now we are looking for a path + implied library function
            if split_path.len() > 1 {
                let func_name = split_path.pop().unwrap_or_default();
                let path = split_path.join(".");

                // using Base.LoadVariable as a meta instruction for accuracy
                // var will be loaded onto the env.stack!
                Base::LoadVariable(path.into(), false, false).exec(env, graph)?;
                let var = env.stack.pop().ok_or(Error::StackError)?;

                let libname = var.lib_name(&graph);
                return Ok(CallContext { lib: Some(libname), stack_arg: Some(StackArg::Var(var)), prototype_self: None, func: SId::from(func_name), captured: None });
            }
            return Err(Error::FuncDne(path.into()));
        }

        if let Some(obj) = context.read().try_obj() {
            // self.path.function();
            // super.path.function();
            if let Ok(res) = self.object_search_split(&split_path, obj, env, graph) {
                return Ok(res);
            }
        }
        if split_path.len() < 2 {
            // var.split('.'); // string variable for example
            let libname = context.read().lib_name(&graph);
            return Ok(CallContext { lib: Some(libname), stack_arg: Some(StackArg::Var(Variable::refval(context))), prototype_self: None, func: SId::from(split_path[0]), captured: None });
        }

        Err(Error::FuncDne(path.into()))
    }

    /// `object_search` for one name on an object (Ex. `self.f()`): the same steps, in the same order, without making
    /// paths from strings. Its library steps look for a field named "" (the path before the name), as object_search's do.
    fn object_search_name(&self, func_name: &str, start: NodeRef, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallContext, Error> {
        let node = SPath::reachable(graph, Some(start.clone()));

        // A function on the object first (always highest priority)
        if let Some(node) = &node {
            if let Some(func) = Func::func(graph, node, &SId::from(func_name)) {
                return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func, captured: None });
            }
        }

        // A field on the object next that is a function
        if let Some(field) = Field::field_on(graph, node.clone(), func_name) {
            if let Some(field) = graph.get_stof_data::<Field>(&field) {
                if let Some(func) = field.value.try_func() {
                    return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func: func.dref, captured: func.captured });
                }
            }
        }

        // A function on the object's prototype (the object as it is, as object_search has it with no path)
        for prototype in Prototype::prototype_nodes(graph, &start, false) {
            if let Ok(mut res) = self.object_search(func_name, Some(prototype), env, graph, true) {
                res.prototype_self = Some(Arc::new(Base::Literal(Val::Obj(start.clone()))));
                return Ok(res);
            }
        }

        // The library steps, with the empty path before the name (a field, then an object, named "")
        if let Some(field_ref) = Field::field_on(graph, node, "") {
            if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                let value = if field.is_private() && !field_ref.data_nodes(graph).contains(&env.self_ptr()) {
                    ValRef::new(Val::Null)
                } else {
                    graph.field_val(&field_ref, &field.value, false)
                };
                let libname = value.read().lib_name(&graph);
                return Ok(CallContext {
                    lib: Some(libname),
                    stack_arg: Some(StackArg::Var(Variable::refval(value))),
                    prototype_self: None,
                    func: SId::from(func_name),
                    captured: None,
                });
            }
        }
        if let Some(obj) = SPath::reachable(graph, SPath::walk(graph, Some(start), &[SId::from("")])) {
            return Ok(CallContext {
                lib: Some(literal!("Obj")),
                stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Obj(obj))))),
                prototype_self: None,
                func: SId::from(func_name),
                captured: None,
            });
        }
        Err(Error::FuncDne(func_name.into()))
    }

    /// `object_search` for a path split at its dots, from an object: a path of names (Ex. `customers.get`) is walked
    /// once (see `object_search_names`); one name, or a path with a type in it, is searched as it is.
    fn object_search_split(&self, split_path: &[&str], start: NodeRef, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallContext, Error> {
        if !split_path.is_empty() && !split_path.iter().any(|name| name.contains('<')) {
            let (func_name, names) = split_path.split_last().expect("a path");
            let names: Vec<SId> = names.iter().map(|name| SId::from(*name)).collect();
            return self.object_search_names(&names, func_name, start, env, graph);
        }
        self.object_search(&split_path.join("."), Some(start), env, graph, false)
    }

    /// `object_search` for a path of names on an object, ending in a function's name (Ex. `customers.get` on `self`):
    /// the same steps, in the same order, finding the same thing, with the path walked once. Every step of
    /// object_search finds the object at the path's names (or the one before the last), so this walks to the one
    /// before the last, then one more name, and asks each step of that. Not for a path with a type in it (`<T>`).
    fn object_search_names(&self, names: &[SId], func_name: &str, start: NodeRef, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallContext, Error> {
        if names.is_empty() { return self.object_search_name(func_name, start, env, graph); }
        let (last, before) = names.split_last().expect("a name before the function's");
        let prefix = SPath::walk(graph, Some(start.clone()), before); // what `before` finds, without confinement
        let at = if before.is_empty() {
            SPath::walk(graph, Some(start.clone()), names) // the same as a step from start (a root's, when start is gone)
        } else {
            match &prefix { Some(prefix) => prefix.node(graph).and_then(|node| SPath::step(graph, node, last)).map(|node| node.id.clone()), None => None }
        };
        let node = SPath::reachable(graph, at); // the object at every name (SPath::node of the whole path)

        // A function on the object at the path first (always highest priority)
        if let Some(node) = &node {
            if let Some(func) = Func::func(graph, node, &SId::from(func_name)) {
                return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func, captured: None });
            }
        }

        // A field on the object at the path next that is a function
        if let Some(field) = Field::field_on(graph, node.clone(), func_name) {
            if let Some(field) = graph.get_stof_data::<Field>(&field) {
                if let Some(func) = field.value.try_func() {
                    return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func: func.dref, captured: func.captured });
                }
            }
        }

        // A function on the object's prototype
        if let Some(node) = &node {
            for prototype in Prototype::prototype_nodes(graph, node, false) {
                if let Ok(mut res) = self.object_search(func_name, Some(prototype), env, graph, true) {
                    res.prototype_self = Some(Arc::new(Base::Literal(Val::Obj(node.clone()))));
                    return Ok(res);
                }
            }
        }

        // A field at the path (the last name on the object before it), for a library call on its value
        let reachable_prefix = SPath::reachable(graph, prefix.clone());
        if let Some(field_ref) = Field::field_on(graph, reachable_prefix.clone(), last.as_ref()) {
            if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                // private fields read as null outside their own object (like `obj.field`)
                let value = if field.is_private() && !field_ref.data_nodes(graph).contains(&env.self_ptr()) {
                    ValRef::new(Val::Null)
                } else {
                    // a copy when the field is guarded (sealed, or outside what confined code may change)
                    graph.field_val(&field_ref, &field.value, false)
                };
                let libname = value.read().lib_name(&graph);
                return Ok(CallContext {
                    lib: Some(libname),
                    stack_arg: Some(StackArg::Var(Variable::refval(value))),
                    prototype_self: None,
                    func: SId::from(func_name),
                    captured: None,
                });
            }
        }

        // A function at the path, for a Fn library call on it (Ex. self.price.params())
        if let Some(prefix) = &reachable_prefix {
            if let Some(func) = Func::func(graph, prefix, last) {
                return Ok(CallContext {
                    lib: Some(literal!("Fn")),
                    stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Fn(func.into()))))),
                    prototype_self: None,
                    func: SId::from(func_name),
                    captured: None,
                });
            }
        }

        // An object at the path, for an Obj library call on it (Ex. self.a.b.c.parent(), where c is a node but not a field)
        if let Some(obj) = node {
            return Ok(CallContext {
                lib: Some(literal!("Obj")),
                stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Obj(obj))))),
                prototype_self: None,
                func: SId::from(func_name),
                captured: None,
            });
        }
        Err(Error::FuncDne(format!("{}.{}", names.iter().map(|name| name.as_ref()).collect::<Vec<_>>().join("."), func_name).into()))
    }

    /// Use the remaining path to find a function at the path starting at an object.
    /// This should include any prototypes that the object has.
    fn object_search(&self, path: &str, start: Option<NodeRef>, env: &mut ProcEnv, graph: &mut Graph, in_proto: bool) -> Result<CallContext, Error> {
        let mut allow_node_contemplation = true;

        // If we are in a prototype, check to see if the path has a specific type associated with it Ex. special_func<MyType>().
        // If there's a special type and this node has the wrong typename, don't allow a function to resolve on it.
        let mut adjusted_path = std::borrow::Cow::Borrowed(path); // only copied when a type is named below
        if in_proto && path.contains("<") {
            if let Some(node) = &start {
                if let Some(node) = node.node(&graph) {
                    let mut type_path = path.split("<").collect::<Vec<_>>();
                    if let Some(type_attr) = node.attributes.get(PROTOTYPE_TYPE_ATTR.as_str()) {
                        match type_attr {
                            Val::Str(name) => {
                                adjusted_path = type_path.pop().unwrap().trim_end_matches(">").to_string().into();
                                if adjusted_path.as_ref() != name.as_str() {
                                    allow_node_contemplation = false;
                                } else {
                                    adjusted_path = type_path.join("<").into();
                                }
                            },
                            _ => {
                                adjusted_path = type_path.pop().unwrap().trim_end_matches(">").to_string().into();
                                if adjusted_path.as_ref() != node.name.as_ref() {
                                    allow_node_contemplation = false;
                                } else {
                                    adjusted_path = type_path.join("<").into();
                                }
                            }
                        }
                    }
                }
            }
        }
        
        if allow_node_contemplation {
            // Look for a function on the object at the path first (always highest priority)
            if let Some(func) = Func::func_from_path(graph, &adjusted_path, start.clone()) {
                // prototype_self gets set below
                return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func, captured: None });
            }

            // Look for a field on the object at the path next that is a function
            if let Some(field) = Field::field_from_path(graph, &adjusted_path, start.clone()) {
                if let Some(field) = graph.get_stof_data::<Field>(&field) {
                    if let Some(func) = field.value.try_func() {
                        // prototype_self will get set below
                        return Ok(CallContext { lib: None, stack_arg: None, prototype_self: None, func: func.dref, captured: func.captured });
                    }
                }
            }
        }

        // Look for a prototype that this object has next
        {
            let mut proto_context = start.clone();
            let (proto_path, func_name) = path.rsplit_once('.').unwrap_or(("", path));

            if !proto_path.is_empty() {
                if let Some(node) = graph.find_node_named(proto_path, proto_context.clone()) {
                    proto_context = Some(node);
                } else {
                    proto_context = None; // not valid since we have additional path
                }
            }
            if let Some(node) = proto_context {
                for prototype in Prototype::prototype_nodes(graph, &node, false) {
                    // by making this recursive, we fulfill the sub-typing lookups ("extends" types)
                    if let Ok(mut res) = self.object_search(func_name, Some(prototype), env, graph, true) {
                        if !in_proto {
                            // add this node to the self stack and mark as a prototype
                            res.prototype_self = Some(Arc::new(Base::Literal(Val::Obj(node))));
                        }
                        return Ok(res);
                    }
                }
            }
        }

        // Look for a static function on a prototype (only works with "type" objects, not regular objects as a prototype)
        // Ex. <MyType>.static_function();
        if !in_proto && path.starts_with('<') && path.contains('.') && path.contains('>') {
            let end_index = path.find('>').unwrap();
            let (mut first, mut last) = path.split_at(end_index);
            first = first.trim_start_matches('<');
            last = last.trim_start_matches('>').trim_start_matches('.');

            let mut obj_type = Type::Obj(first.into());
            obj_type.obj_to_proto(graph, Some(env.self_ptr()));
            match obj_type {
                Type::Obj(proto_id) => {
                    if proto_id.node_exists(graph) {
                        return self.object_search(last, Some(proto_id), env, graph, false);
                    }
                },
                _ => {}
            }
        }

        if allow_node_contemplation {
            // Look for a field (or obj) on the object at the path minus the func name for a library call on that field
            let (pth, func_name) = adjusted_path.rsplit_once('.').unwrap_or(("", adjusted_path.as_ref()));
            if start.is_some() {
                if let Some(field_ref) = Field::field_from_path(graph, pth, start.clone()) {
                    if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                        // private fields read as null outside their own object (like `obj.field`)
                        let value = if field.is_private() && !field_ref.data_nodes(graph).contains(&env.self_ptr()) {
                            ValRef::new(Val::Null)
                        } else {
                            // a copy when the field is guarded (sealed, or outside what confined code may change)
                            graph.field_val(&field_ref, &field.value, false)
                        };
                        let libname = value.read().lib_name(&graph);
                        return Ok(CallContext {
                            lib: Some(libname),
                            stack_arg: Some(StackArg::Var(Variable::refval(value))),
                            prototype_self: None,
                            func: SId::from(func_name),
                            captured: None,
                        });
                    }
                }

                // A function on an object, for a Fn library call on it (Ex. self.price.params())
                if !pth.is_empty() {
                    if let Some(func) = Func::func_from_path(graph, pth, start.clone()) {
                        return Ok(CallContext {
                            lib: Some(literal!("Fn")),
                            stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Fn(func.into()))))),
                            prototype_self: None,
                            func: SId::from(func_name),
                            captured: None,
                        });
                    }
                }

                // Only search for a node if there is a designated start, as we don't want to match everything in the graph
                // Ex. self.a.b.c.parent(), where c is a node but not a field
                if let Some(obj) = graph.find_node_named(pth, start.clone()) {
                    return Ok(CallContext {
                        lib: Some(literal!("Obj")),
                        stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Obj(obj))))),
                        prototype_self: None,
                        func: SId::from(func_name),
                        captured: None,
                    });
                }
            } else if start.is_none() && graph.roots.len() > 0 {
                // Only an Obj library call if Obj has this function; otherwise let the caller fall back to a
                // library of the same name (Ex. a "Num" root without "round" must not break Num.round(..))
                let obj_func = graph.has_libfunc(&literal!("Obj"), func_name);
                // Absolute path (starts at a graph root), like every other path without self/super
                if let Some(obj) = graph.find_node_named(pth, None).filter(|_| obj_func || !graph.libfuncs.contains_key(pth)) {
                    return Ok(CallContext {
                        lib: Some(literal!("Obj")),
                        stack_arg: Some(StackArg::Ins(Arc::new(Base::Literal(Val::Obj(obj))))),
                        prototype_self: None,
                        func: SId::from(func_name),
                        captured: None,
                    });
                }
            }
        }

        Err(Error::FuncDne(path.into()))
    }

    /// Call library function.
    /// This is from exec after we've concluded this is a lib func.
    pub(self) fn call_libfunc(&self, func: Arc<LibCall>, stack_arg: Option<StackArg>, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // Record symbol scope depth for poping later
        let scope_depth = env.table.scopes.len();
        let while_depth = env.loop_stack.len();
        let try_depth = env.try_stack.len();

        let params = &func.params;
        let is_async = func.is_async;
        let unbounded = func.unbounded_args;
        let func_name = || format!("{}.{}", func.library, func.name);

        // Arguments, in parameter order: an instruction (the value the call is on, a default, or an extra named
        // argument), one of this call's arguments (its flattened instructions are shared), or the value the call is on
        // as it is (pushed onto the stack below, before the other arguments run)
        enum Arg { Ins(Arc<dyn Instruction>), Given(usize), Receiver }
        let mut named_args = Vec::new();
        let mut args = Vec::with_capacity(self.args.len() + 1);
        let mut receiver = None;
        match stack_arg {
            Some(StackArg::Ins(ins)) => args.push(Arg::Ins(ins)),
            // an async call runs in a process of its own (with a stack of its own): it loads the value there
            Some(StackArg::Var(var)) if is_async => args.push(Arg::Ins(Arc::new(Base::Variable(var)))),
            Some(StackArg::Var(var)) => { receiver = Some(var); args.push(Arg::Receiver); },
            None => {},
        }
        for (position, arg) in self.args.iter().enumerate() {
            if let Some(named) = arg.as_dyn_any().downcast_ref::<NamedArg>() {
                match params.iter().position(|param| param.name == named.name) {
                    Some(index) => named_args.push((index, position)),
                    None if unbounded => args.push(Arg::Ins(arg.clone())),
                    None => return Err(args_error(&func_name(), params, format!("unknown argument '{}'", named.name))),
                }
            } else {
                args.push(Arg::Given(position));
            }
        }
        if !named_args.is_empty() {
            named_args.sort_by(|a, b| a.0.cmp(&b.0));
            for (index, position) in named_args {
                while index > args.len() {
                    if let Some(param) = params.get(args.len()) {
                        if let Some(default) = &param.default {
                            args.push(Arg::Ins(default.clone()));
                        } else {
                            return Err(args_error(&func_name(), params, format!("missing argument '{}'", param.name.as_ref())));
                        }
                    } else {
                        return Err(args_error(&func_name(), params, count_problem(args.len(), params)));
                    }
                }
                args.insert(index, Arg::Given(position));
            }
        }
        while args.len() < params.len() {
            match &params[args.len()].default {
                Some(default) => args.push(Arg::Ins(default.clone())),
                None => break,
            }
        }
        if !unbounded && (args.len() != params.len()) {
            return Err(args_error(&func_name(), params, count_problem(args.len(), params)));
        }
        // Code in a confined sealed part: what it gives the library and what comes back must be within its reach
        let confined = !graph.confined.is_empty();
        let base = env.stack.len();

        // Evaluate every argument in the caller's scope first (each cast to its parameter's type), then start the
        // library function's scope
        let flat_args = self.flat_args();
        let mut instructions = Instructions::with_capacity(args.len() * 3 + 9);
        // an async call evaluates its arguments in its own process: a scope of their own there, popped (and its
        // `using` values dropped, Ex. `f(using new {..})`) with the call's other scopes when it ends
        if is_async { instructions.push(PUSH_SYMBOL_SCOPE.clone()); }
        for (index, arg) in args.iter().enumerate() {
            match arg {
                Arg::Ins(ins) => instructions.push(ins.clone()),
                Arg::Given(position) => instructions.instructions.extend(flat_args.args[*position].iter().cloned()),
                Arg::Receiver => continue, // cast as it's pushed, below
            }
            if let Some(Some(cast)) = func.arg_casts.get(index) {
                instructions.push(cast.clone());
            }
        }
        if confined {
            instructions.push(Arc::new(ConfineIns::Args { count: args.len(), lib: func.library.clone(), func: func.name.as_str().into() }));
        }
        instructions.push(PUSH_SYMBOL_SCOPE.clone());
        if func.args_to_symbol_table {
            // bind from the stack: the last argument is on top
            for index in (0..args.len().min(params.len())).rev() {
                instructions.push(func.declares[index].clone()); // these keep their type
            }
        }

        // Push the function instructions
        let func_instructions = func.func.deref()(self.as_ref, args.len(), env, graph)?;
        instructions.instructions.extend(func_instructions.instructions);

        if !is_async {
            if let Some(cast) = &func.return_cast {
                instructions.push(cast.clone());
            }
            if confined {
                instructions.push(Arc::new(ConfineIns::Result { base, lib: func.library.clone(), func: func.name.as_str().into() }));
            }
        }

        // Cleanup stacks: back to the try, loop, and scope depths the call started at
        instructions.push(Arc::new(Base::PopUntil(try_depth, while_depth, scope_depth)));

        // The value the call is on, first on the stack (cast to the first parameter's type, as an argument is), now
        // that the library function's instructions are made: they run after it and the other arguments
        if let Some(mut receiver) = receiver {
            if let Some(param) = params.first() {
                if !param.param_type.empty() { receiver.cast(&param.param_type, graph, Some(env.self_ptr()))?; }
            }
            env.stack.push(receiver);
        }

        // Handle async function call
        if is_async {
            let inner_rtype = func.return_type.clone().unwrap_or(Type::Void);
            let mut async_instructions = Instructions::default();
            async_instructions.push(Arc::new(Base::Spawn(Arc::new((instructions, inner_rtype))))); // adds a Promise<rtype> to the stack when executed!
            async_instructions.push(SUSPEND.clone()); // make sure to spawn the process right after with the runtime... this is not an await
            Ok(Some(async_instructions))
        } else {
            Ok(Some(instructions))
        }
    }
}


#[derive(Debug)]
pub(self) struct CallContext {
    pub lib: Option<ArcStr>,
    pub prototype_self: Option<Arc<dyn Instruction>>,
    pub func: SId,
    /// What an arrow captured where it was evaluated, when the call came from its value.
    pub captured: Option<Captured>,
    pub stack_arg: Option<StackArg>,
}

/// The value a library call is on (its first argument): an instruction that loads it, or the value itself.
pub(self) enum StackArg {
    Ins(Arc<dyn Instruction>),
    Var(Variable),
}


#[typetag::serde(name = "FuncCall")]
impl Instruction for FuncCall {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let func_context;
        match self.get_func_context(env, graph) {
            Ok(ctx) => func_context = ctx,
            Err(err) => {
                if self.cnull {
                    let mut instructions = Instructions::default();
                    instructions.push(Arc::new(Base::Literal(Val::Null)));
                    return Ok(Some(instructions));
                }
                return Err(err);
            }
        }
        
        // If this is a library function context, then make that call instead
        if let Some(libname) = func_context.lib {
            let name = func_context.func.as_ref();
            if let Some(func) = graph.libfunc(&libname, name) {
                return self.call_libfunc(func, func_context.stack_arg, env, graph);
            }
            if self.cnull {
                let mut instructions = Instructions::default();
                instructions.push(Arc::new(Base::Literal(Val::Null)));
                return Ok(Some(instructions));
            }
            return Err(Error::FuncDne(format!("{libname}.{name}")));
        }

        let func = func_context.func;
        let context_captured = func_context.captured; // an arrow's, from the value the call came from

        // What the call needs from the function, read while it's borrowed from the graph (nothing is copied)
        let Some(func_data) = graph.get_stof_data::<Func>(&func) else {
            if self.cnull {
                let mut instructions = Instructions::default();
                instructions.push(Arc::new(Base::Literal(Val::Null)));
                return Ok(Some(instructions));
            }
            return Err(Error::FuncDne(format!("Data Ptr not Func")));
        };
        let params = &func_data.params;
        let binds = func_data.binds();
        let rtype = func_data.return_type.clone();
        // Only async if we have the attribute and we are not a top level function
        let is_async = func_data.attributes.contains_key(ASYNC_FUNC_ATTR.as_str()) && env.call_stack.len() > 0;
        // Should this function add itself to the self stack?
        let unself = func_data.attributes.contains_key(UNSELF_FUNC_ATTR.as_str());
        // Arrow functions see the caller's variables (closure-like); named functions start a boundary
        let arrow = func_data.attributes.contains_key(ARROW_FUNC_ATTR.as_str());
        let captured = if arrow { context_captured } else { None };

        // only computed when the arguments are invalid
        let func_name = || func.data_name(graph).map(|name| name.to_string()).unwrap_or_else(|| "fn".to_string());
        // Arguments, in parameter order: Some(which of this call's arguments) or None (use the param's default)
        let mut named_args = Vec::new();
        let mut args: Vec<Option<usize>> = Vec::new();
        for (position, arg) in self.args.iter().enumerate() {
            if let Some(named) = arg.as_dyn_any().downcast_ref::<NamedArg>() {
                match params.iter().position(|param| param.name == named.name) {
                    Some(index) => named_args.push((index, position)),
                    None => return Err(args_error(&func_name(), params, format!("unknown argument '{}'", named.name))),
                }
            } else {
                args.push(Some(position));
            }
        }
        if !named_args.is_empty() {
            named_args.sort_by(|a, b| a.0.cmp(&b.0));
            for (index, position) in named_args {
                while index > args.len() {
                    if params.get(args.len()).map(|param| param.default.is_some()).unwrap_or(false) {
                        args.push(None);
                    } else {
                        return Err(args_error(&func_name(), params, count_problem(args.len(), params)));
                    }
                }
                args.insert(index, Some(position));
            }
        }
        while args.len() < params.len() && params[args.len()].default.is_some() {
            args.push(None);
        }
        if args.len() != params.len() {
            return Err(args_error(&func_name(), params, count_problem(args.len(), params)));
        }
        let uses_defaults = args.iter().any(|arg| arg.is_none());
        let native = !is_async && !uses_defaults;
        let defaults = args.iter().enumerate().map(|(index, arg)| if arg.is_none() { params[index].default.clone() } else { None }).collect::<Vec<_>>();
        let (body, body_tags, epilogue) = if native { (Some(func_data.body_code()), Some(func_data.body_tags()), Some(func_data.epilogue())) } else { (None, None, None) };
        let func_instructions = func_data.body();

        // A self override (prototype self or oself) is evaluated first, in the caller's scope; it stays on the
        // stack under the arguments until the call pushes it as self, after the parameters are bound.
        let self_override = func_context.prototype_self.as_ref().or(self.oself.as_ref()).cloned();
        let self_on_stack = self_override.is_some();
        // Else self is the function's object (the first one that still exists), or the main root
        let self_node = if self_on_stack || unself { None } else {
            let found = func.data(graph).and_then(|data| data.nodes.iter().find(|nref| nref.node_exists(graph)).cloned());
            Some(match found { Some(nref) => nref, None => graph.ensure_main_root() })
        };
        let flat_args = self.flat_args();

        if native {
            // A native call: the arguments (in the caller's scope, each cast to its parameter's type), then CallIns,
            // which does the rest in one step and runs the function's shared body and epilogue as frames
            let mut instructions = Instructions::with_capacity(args.len() * 3 + 2);
            if let Some(self_override) = self_override { instructions.push(self_override); }
            for (index, arg) in args.iter().enumerate() {
                if let Some(position) = arg {
                    instructions.instructions.extend(flat_args.args[*position].iter().cloned());
                    instructions.push(binds[index].0.clone());
                }
            }
            instructions.push(Arc::new(CallIns {
                func,
                binds: Some(binds),
                body,
                body_tags,
                epilogue,
                arrow,
                captured,
                self_on_stack,
                self_node,
                returns_value: !rtype.empty(),
            }));
            return Ok(Some(instructions));
        }

        // An async call (spawned with its whole expansion) or one using parameter defaults (they run inside the
        // function, before self is pushed): the call as instructions

        // the return tag goes right after the function's own instructions (pushed below, not onto the function's
        // stored instructions: changing that shared vector copies part of it on every call)
        let return_tag: Arc<dyn Instruction> = Arc::new(Base::Tag(func.as_ref().into()));

        // Record the current table depth, because we need to pop until we get back here at the end
        let scope_depth = env.table.scopes.len();
        let while_depth = env.loop_stack.len();
        let try_depth = env.try_stack.len();
       
        let mut instructions = Instructions::with_capacity(self.args.len() * 2 + defaults.len() * 3 + 25);
        if let Some(self_override) = self_override { instructions.push(self_override); }
        // an async call evaluates its arguments in its own process: a scope of their own there, popped (and its
        // `using` values dropped, Ex. `f(using new {..})`) with the call's other scopes when it ends
        if is_async { instructions.push(PUSH_SYMBOL_SCOPE.clone()); }

        // Evaluate the explicit arguments in the caller's scope, before the call starts (an argument never
        // sees the callee's parameters, and "this" is still the caller).
        for (index, arg) in args.iter().enumerate() {
            if let Some(position) = arg {
                instructions.instructions.extend(flat_args.args[*position].iter().cloned());
                instructions.push(binds[index].0.clone());
            }
        }

        // Start the call: call stack, return, and the function's own scope (a boundary: the function never
        // sees its caller's variables)
        instructions.push(Arc::new(Base::EnterCall(func.clone())));
        instructions.push(if arrow { Arc::new(ArrowScope { captured }) } else { PUSH_FUNCTION_SCOPE.clone() });

        // Bind the explicit parameters from the stack (the last argument is on top)
        for (index, arg) in args.iter().enumerate().rev() {
            if arg.is_some() {
                instructions.push(binds[index].1.clone()); // these keep their type
            }
        }
        // Then defaults, in order, inside the function (a default can use earlier params, Ex. fn f(a, b = a * 2))
        for (index, default) in defaults.into_iter().enumerate() {
            if let Some(default) = default {
                instructions.push(default);
                instructions.push(binds[index].0.clone());
                instructions.push(binds[index].1.clone());
            }
        }

        // Add self to self stack
        let mut pushed_self = false;
        if self_on_stack {
            instructions.push(PUSH_SELF.clone());
            pushed_self = true;
        } else if let Some(nref) = self_node {
            pushed_self = true;
            instructions.push(Arc::new(Base::Literal(Val::Obj(nref))));
            instructions.push(PUSH_SELF.clone());
        }

        // Push the yield instruction after everything has been set up
        instructions.push(YIELD.clone());

        // Push the function instructions
        if !rtype.empty() {
            instructions.push(PUSH_VAL_RET.clone());
            instructions.push(func_instructions);
            instructions.push(return_tag);
            instructions.push(VALIDATE_FN_RET.clone());
            if !is_async { // await will perform the cast lazily
                instructions.push(Arc::new(Base::Cast(rtype.clone())));
            }
        } else {
            instructions.push(PUSH_VOID_RET.clone());
            instructions.push(func_instructions);
            instructions.push(return_tag);
            instructions.push(VALIDATE_FN_RET.clone());
        }

        // Cleanup stacks
        instructions.push(Arc::new(Base::PopUntil(try_depth, while_depth, scope_depth)));
        instructions.push(EXIT_CALL.clone());
        
        // Pop self stack
        if pushed_self {
            instructions.push(POP_SELF.clone());
        }

        // Handle async function call
        if is_async {
            let mut async_instructions = Instructions::default();
            async_instructions.push(Arc::new(Base::Spawn(Arc::new((instructions, rtype))))); // adds a Promise<rtype> to the stack when executed!
            async_instructions.push(SUSPEND.clone()); // make sure to spawn the process right after with the runtime... this is not an await
            Ok(Some(async_instructions))
        } else {
            Ok(Some(instructions))
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// The start of a call, after its arguments (see FuncCall): it enters the call (the call stack, sealed parts, the
/// return tag), pushes the function's scope, binds the parameters from the stack, pushes `self`, and records what the
/// call's end puts back (proc::CallRecord), in one step. The process runs it (see Instructions::exec), pushing the
/// function's epilogue and body (both shared by every call, see Func) as frames, so a call builds nothing but its
/// record. Made per call, never stored in documents.
pub struct CallIns {
    pub func: DataRef,
    /// How each parameter is declared (Func::binds); the arguments were cast before this.
    #[serde(skip)]
    pub binds: Option<Arc<Vec<(Arc<dyn Instruction>, Arc<dyn Instruction>)>>>,
    #[serde(skip)]
    pub body: Option<Arc<Vec<Arc<dyn Instruction>>>>,
    /// Where each tag is in the body (see Func::body_tags).
    #[serde(skip)]
    pub body_tags: Option<Arc<crate::runtime::instruction::TagIndex>>,
    #[serde(skip)]
    pub epilogue: Option<Arc<Vec<Arc<dyn Instruction>>>>,
    /// An arrow function: its scope holds what it captured (named functions start a boundary).
    pub arrow: bool,
    #[serde(skip)]
    pub captured: Option<Captured>,
    /// `self` is on the stack under the arguments (a prototype's, or an override).
    pub self_on_stack: bool,
    /// Else, this object is `self` (None: the function doesn't push one).
    pub self_node: Option<NodeRef>,
    /// The function returns a value (the body has to leave one).
    pub returns_value: bool,
}
impl CallIns {
    /// Everything this call does before its body runs. The process runs the body and epilogue after it.
    pub fn enter(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<(), Error> {
        let record_depths = (env.call_stack.len(), env.try_stack.len(), env.loop_stack.len(), env.table.scopes.len());

        // the call stack (and sealed parts), as EnterCall does
        env.call_stack.push(self.func.clone());
        if !env.confines.is_empty() || !graph.seals.confines.is_empty() {
            if let Err(error) = env.enter_confined(&self.func, graph) {
                env.call_stack.pop();
                return Err(error);
            }
        }
        env.return_stack.push(CALL_RETURN_TAG);

        // the function's own scope, then its parameters from the stack (the last argument is on top)
        if self.arrow { env.table.push_captured(self.captured.clone()); } else { env.table.push_boundary(); }
        if let Some(binds) = &self.binds {
            for (_, declare) in binds.iter().rev() {
                declare.exec(env, graph)?; // a declaration never expands
            }
        }

        // self
        let mut pushed_self = false;
        if self.self_on_stack {
            match env.stack.pop().and_then(|var| var.try_obj()) {
                Some(obj) => env.self_stack.push(obj),
                None => return Err(Error::SelfStackError),
            }
            pushed_self = true;
        } else if let Some(nref) = &self.self_node {
            env.self_stack.push(nref.clone());
            pushed_self = true;
        }

        // what the body has to leave on the stack, and what the call's end puts back
        env.ret_valid_stack.push(if self.returns_value { env.stack.len() + 1 } else { env.stack.len() });
        let (call_depth, try_depth, loop_depth, scope_depth) = record_depths;
        env.call_records.push(CallRecord { call_depth, try_depth, loop_depth, scope_depth, pushed_self });
        Ok(())
    }
}
#[typetag::serde(name = "CallIns")]
impl Instruction for CallIns {
    /// The process runs a call with `enter` and frames (see Instructions::exec); this is the same as instructions.
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        self.enter(env, graph)?;
        let mut instructions = Instructions::with_capacity(3);
        instructions.push(YIELD.clone());
        if let Some(body) = &self.body { instructions.push(Arc::new(Base::Run(body.clone()))); }
        if let Some(epilogue) = &self.epilogue { instructions.push(Arc::new(Base::Run(epilogue.clone()))); }
        Ok(Some(instructions))
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Named argument instruction.
/// Use this in function args when you want to insert a named argument.
/// Function knows how to take care of this.
pub struct NamedArg {
    pub name: SId,
    pub ins: Arc<dyn Instruction>,
}
#[typetag::serde(name = "NamedArg")]
impl Instruction for NamedArg {
    fn exec(&self, _env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let mut instructions = Instructions::default();
        instructions.push(self.ins.clone());
        Ok(Some(instructions))
    }
}
