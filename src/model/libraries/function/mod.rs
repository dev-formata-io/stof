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
use std::{ops::Deref, sync::Arc};
use arcstr::{literal, ArcStr};
use imbl::{vector, OrdMap, Vector};
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use crate::{model::{ASYNC_FUNC_ATTR, Func, Graph, Prototype, function::ops::fn_bind, libraries::function::ops::{fn_attributes, fn_set_attribute, fn_remove_attribute, fn_call, fn_call_on, fn_data, fn_exp_call, fn_exp_call_on, fn_has_attr, fn_id, fn_is_async, fn_name, fn_obj, fn_objs, fn_params, fn_return_type}}, runtime::{Error, Val, Variable, instruction::{Instruction, Instructions}, instructions::{Base, call::FuncCall}, proc::ProcEnv}};
mod ops;


/// Library name.
pub(self) const FUNC_LIB: ArcStr = literal!("Fn");


/// Add the function library to a graph.
pub fn insert_fn_lib(graph: &mut Graph) {
    graph.insert_libfunc(fn_id());
    graph.insert_libfunc(fn_data());
    graph.insert_libfunc(fn_bind());
    graph.insert_libfunc(fn_name());
    graph.insert_libfunc(fn_params());
    graph.insert_libfunc(fn_return_type());
    graph.insert_libfunc(fn_has_attr());
    graph.insert_libfunc(fn_attributes());
    graph.insert_libfunc(fn_set_attribute());
    graph.insert_libfunc(fn_remove_attribute());
    graph.insert_libfunc(fn_obj());
    graph.insert_libfunc(fn_objs());
    graph.insert_libfunc(fn_is_async());
    graph.insert_libfunc(fn_call());
    graph.insert_libfunc(fn_call_on());
    graph.insert_libfunc(fn_exp_call_on());
    graph.insert_libfunc(fn_exp_call());
}


lazy_static! {
    pub(self) static ref ID: Arc<dyn Instruction> = Arc::new(FuncIns::Id);
    pub(self) static ref DATA: Arc<dyn Instruction> = Arc::new(FuncIns::Data);
    pub(self) static ref BIND: Arc<dyn Instruction> = Arc::new(FuncIns::Bind);
    pub(self) static ref NAME: Arc<dyn Instruction> = Arc::new(FuncIns::Name);
    pub(self) static ref PARAMS: Arc<dyn Instruction> = Arc::new(FuncIns::Params);
    pub(self) static ref RETURN_TYPE: Arc<dyn Instruction> = Arc::new(FuncIns::ReturnType);
    pub(self) static ref HAS_ATTR: Arc<dyn Instruction> = Arc::new(FuncIns::HasAttr);
    pub(self) static ref ATTRIBUTES: Arc<dyn Instruction> = Arc::new(FuncIns::Attributes);
    pub(self) static ref SET_ATTRIBUTE: Arc<dyn Instruction> = Arc::new(FuncIns::SetAttribute);
    pub(self) static ref REMOVE_ATTRIBUTE: Arc<dyn Instruction> = Arc::new(FuncIns::RemoveAttribute);
    pub(self) static ref OBJ: Arc<dyn Instruction> = Arc::new(FuncIns::Obj);
    pub(self) static ref OBJS: Arc<dyn Instruction> = Arc::new(FuncIns::Objs);
    pub(self) static ref IS_ASYNC: Arc<dyn Instruction> = Arc::new(FuncIns::IsAsync);
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Func instructions.
pub enum FuncIns {
    Id,
    Data,
    Bind,
    Name,
    Params,
    ReturnType,
    HasAttr,
    Attributes,
    Obj,
    Objs,
    IsAsync,
    Call(usize),
    ExpandCall(usize),
    /// Call with self as the given object (arg count, expand collections).
    CallOn(usize, bool),
    // new variants go last: BSTF stores the variant's index
    SetAttribute,
    RemoveAttribute,
}
#[typetag::serde(name = "FuncIns")]
impl Instruction for FuncIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            Self::Id => {
                if let Some(val) = env.stack.pop() {
                    if let Some(dref) = val.try_func() {
                        env.stack.push(Variable::val(Val::Str(dref.as_ref().into())));
                        return Ok(None);
                    }
                }
                Err(Error::FnId)
            },
            Self::Data => {
                if let Some(val) = env.stack.pop() {
                    if let Some(dref) = val.try_func() {
                        env.stack.push(Variable::val(Val::Data(dref.dref)));
                        return Ok(None);
                    }
                }
                Err(Error::FnData)
            },
            Self::Bind => {
                if let Some(to_var) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        if let Some(to_ref) = to_var.try_obj() {
                            if let Some(dref) = var.try_data_or_func() {
                                let mut moved = false;
                                let mut existing = dref.data_nodes(&graph);
                                existing.remove(&to_ref); // can bind to an existing node
                                if graph.attach_data(&to_ref, &dref) {
                                    for nref in existing {
                                        graph.remove_data(&dref, Some(nref));
                                    }
                                    moved = true;
                                }
                                env.stack.push(Variable::val(Val::Bool(moved)));
                                return Ok(None);
                            }
                        }
                    }
                }
                Err(Error::FnBind)
            },
            Self::Name => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        if let Some(data) = dref.data(&graph) {
                            env.stack.push(Variable::val(Val::Str(data.name.as_ref().into())));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnName)
            },
            Self::Params => {
                let detailed = env.stack.pop().is_some_and(|var| matches!(var.get(), Val::Bool(true)));
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                            let mut params = vector![];
                            for param in func.params.iter() {
                                let name = Item::new(Val::Str(param.name.as_ref().into()));
                                let ptype = Item::new(Val::Str(param.param_type.rt_type_of(&graph)));
                                if detailed {
                                    let mut map = imbl::OrdMap::default();
                                    map.insert(Item::new(Val::Str("name".into())), name);
                                    map.insert(Item::new(Val::Str("type".into())), ptype);
                                    map.insert(Item::new(Val::Str("default".into())), Item::new(Val::Bool(param.default.is_some())));
                                    params.push_back(Item::new(Val::Map(map)));
                                } else {
                                    params.push_back(Item::new(Val::Tup(Box::new(vector![name, ptype]))));
                                }
                            }
                            env.stack.push(Variable::val(Val::List(Box::new(params))));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnParams)
            },
            Self::ReturnType => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                            env.stack.push(Variable::val(Val::Str(func.return_type.rt_type_of(&graph))));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnReturnType)
            },
            Self::HasAttr => {
                if let Some(attr_var) = env.stack.pop() {
                    if let Some(var) = env.stack.pop() {
                        if let Some(dref) = var.try_func() {
                            if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                                match attr_var.read().deref() {
                                    Val::Str(attr) => {
                                        let res = func.attributes.contains_key(attr.as_str());
                                        env.stack.push(Variable::val(Val::Bool(res)));
                                        return Ok(None);
                                    },
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Err(Error::FnHasAttr)
            },
            Self::Attributes => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                            let mut map = OrdMap::default();
                            for (k, v) in &func.attributes {
                                map.insert(Item::new(Val::Str(ArcStr::from(k))), Item::new(v.clone()));
                            }
                            env.stack.push(Variable::val(Val::Map(map)));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnAttributes)
            },
            Self::SetAttribute | Self::RemoveAttribute => {
                let value = if matches!(self, Self::SetAttribute) { env.stack.pop() } else { None };
                let name = env.stack.pop();
                let func = env.stack.pop().and_then(|var| var.try_func());
                let (Some(func), Some(name)) = (func, name) else { return Err(Error::FnAttributes) };
                let name = match name.read().deref() {
                    Val::Str(name) => name.to_string(),
                    _ => return Err(Error::FnAttributes),
                };
                let changed = graph.set_attribute(Err(func.dref), &name, value.map(|value| value.get()))?;
                env.stack.push(Variable::val(Val::Bool(changed)));
                Ok(None)
            },
            Self::Obj => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        for node in dref.data_nodes(&graph) {
                            env.stack.push(Variable::val(Val::Obj(node)));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnObj)
            },
            Self::Objs => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        let mut nodes = vector![];
                        for node in dref.data_nodes(&graph) {
                            nodes.push_back(Item::new(Val::Obj(node)));
                        }
                        env.stack.push(Variable::val(Val::List(Box::new(nodes))));
                        return Ok(None);
                    }
                }
                Err(Error::FnObjs)
            },
            Self::IsAsync => {
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                            env.stack.push(Variable::val(Val::Bool(func.attributes.contains_key(ASYNC_FUNC_ATTR.as_str()))));
                            return Ok(None);
                        }
                    }
                }
                Err(Error::FnIsAsync)
            },
            Self::Call(stack_count) => {
                let mut args = vector![];
                if *stack_count > 1 {
                    for _ in 0..(*stack_count - 1) {
                        // Args are pushed in reverse, so push to the front
                        args.push_front(Arc::new(Base::Variable(env.stack.pop().unwrap())) as Arc<dyn Instruction>);
                    }
                }
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(FuncCall {
                            as_ref: false,
                            cnull: false,
                            func: Some(dref),
                            search: None,
                            stack: false,
                            args,
                            oself: None,
                            site: Default::default(),
                        }));
                        return Ok(Some(instructions));
                    }
                }
                Err(Error::FnCall)
            },
            Self::CallOn(stack_count, expand) => {
                // the stack: func, on, then the arguments
                let mut vars = Vec::new();
                for _ in 0..stack_count.saturating_sub(2) {
                    if let Some(var) = env.stack.pop() { vars.push(var); }
                }
                vars.reverse();
                let on = env.stack.pop().and_then(|var| var.try_obj());
                let func = env.stack.pop().and_then(|var| var.try_func());
                let (Some(on), Some(dref)) = (on, func) else {
                    return Err(Error::Custom(literal!("Fn::call_on needs a function and the object to call it on")));
                };
                // only a function the object has: its own, or its type's (as `on.name(..)` would call)
                let mut has = Prototype::prototype_nodes(graph, &on, true);
                has.push(on.clone());
                if !dref.data_nodes(graph).iter().any(|node| has.contains(node)) {
                    return Err(Error::Custom(literal!("Fn::call_on: the object doesn't have that function (its own, or its type's)")));
                }
                let mut args: Vector<Arc<dyn Instruction>> = vector![];
                for var in vars {
                    if *expand {
                        match var.read().deref() {
                            Val::List(items) => {
                                for item in items.iter() { args.push_back(Arc::new(Base::Variable(Variable::from_item(item.clone())))); }
                                continue;
                            },
                            Val::Set(items) => {
                                for item in items { args.push_back(Arc::new(Base::Variable(Variable::from_item(item.clone())))); }
                                continue;
                            },
                            _ => {},
                        }
                    }
                    args.push_back(Arc::new(Base::Variable(var)));
                }
                let mut instructions = Instructions::default();
                instructions.push(Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    func: Some(dref),
                    search: None,
                    stack: false,
                    args,
                    oself: Some(Arc::new(Base::Literal(Val::Obj(on)))),
                    site: Default::default(),
                }));
                Ok(Some(instructions))
            },
            Self::ExpandCall(stack_count) => {
                let mut args: Vector<Arc<dyn Instruction>> = vector![];
                if *stack_count > 1 {
                    let mut vars = Vec::new();
                    for _ in 0..(*stack_count - 1) {
                        if let Some(var) = env.stack.pop() {
                            vars.push(var);
                        }
                    }
                    for var in vars.into_iter().rev() {
                        match var.read().deref() {
                            Val::List(list_args) => {
                                for larg in list_args.iter() {
                                    args.push_back(Arc::new(Base::Variable(Variable::from_item(larg.clone()))));
                                }
                            },
                            Val::Set(set_args) => {
                                for sarg in set_args {
                                    args.push_back(Arc::new(Base::Variable(Variable::from_item(sarg.clone()))));
                                }
                            },
                            _ => {
                                args.push_back(Arc::new(Base::Variable(Variable::refval(var.cell()))));
                            }
                        }
                    }
                }
                if let Some(var) = env.stack.pop() {
                    if let Some(dref) = var.try_func() {
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(FuncCall {
                            as_ref: false,
                            cnull: false,
                            func: Some(dref),
                            search: None,
                            stack: false,
                            args,
                            oself: None,
                            site: Default::default(),
                        }));
                        return Ok(Some(instructions));
                    }
                }
                Err(Error::FnExpandCall)
            },
        }
    }
}
