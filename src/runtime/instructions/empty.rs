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
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use crate::{model::Graph, runtime::{instruction::{Instruction, Instructions}, instructions::{block::Block, call::{CallStep, FuncCall}, Base}, proc::ProcEnv, Error}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Empty instructions are those that (after all exec) do not modify the current stack.
/// This inserts the instructions to make sure this is the case.
/// Ex. { .. } instruction blocks that have a return value but no declaration or other use (empty expr with a ;).
pub struct EmptyIns {
    pub ins: Arc<dyn Instruction>,
}
impl EmptyIns {
    /// Run this: what `exec` does, with a call (Ex. a statement `self.log(x);`) that runs a shared list (see
    /// `FuncCall::step`) handing that list back with the stack reset after it as one more (the process runs both as
    /// frames, the reset under the call's), so nothing is made for the call.
    pub fn step(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallStep, Error> {
        if let Some(call) = self.ins.as_dyn_any().downcast_ref::<FuncCall>() {
            let size = env.stack.len();
            return Ok(match call.step(env, graph)? {
                CallStep::Shared(code) => {
                    let reset = match POP_UNTIL_LIST.get(size) {
                        Some(list) => list.clone(),
                        None => Arc::new(vec![Arc::new(Base::PopUntilStackCount(size)) as Arc<dyn Instruction>]),
                    };
                    CallStep::Then(code, reset)
                },
                CallStep::Then(code, after) => {
                    let mut instructions = Instructions::default();
                    instructions.push(Arc::new(Base::Run(code)));
                    instructions.push(Arc::new(Base::Run(after)));
                    instructions.push(Arc::new(Base::PopUntilStackCount(size)));
                    CallStep::Expand(Some(instructions))
                },
                // a call that ran in place (nothing left to run): the reset now, as it would run next
                CallStep::Expand(None) => {
                    while env.stack.len() > size { env.stack.pop(); }
                    CallStep::Expand(None)
                },
                CallStep::Expand(res) => {
                    // the call's instructions, then the reset (as exec has them, with the call in place of itself)
                    let mut instructions = res.unwrap_or_default();
                    instructions.push(Arc::new(Base::PopUntilStackCount(size)));
                    CallStep::Expand(Some(instructions))
                },
            });
        }
        self.exec(env, graph).map(CallStep::Expand)
    }
}

#[typetag::serde(name = "EmptyIns")]
impl Instruction for EmptyIns {
    #[inline]
    fn kind(&self) -> crate::runtime::instruction::InsKind<'_> { crate::runtime::instruction::InsKind::Empty(self) }

    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let mut instructions = Instructions::default();
        let size = env.stack.len();
        instructions.push(self.ins.clone());
        instructions.push(Arc::new(Base::PopUntilStackCount(size)));
        Ok(Some(instructions))
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// A value is needed from these instructions (Ex. a declaration's value): if they leave nothing on the stack,
/// like a call to a function that returns nothing, the value is null instead of a missing stack value.
pub struct ValueIns {
    pub ins: Arc<dyn Instruction>,
}
#[typetag::serde(name = "ValueIns")]
impl Instruction for ValueIns {
    #[inline]
    fn kind(&self) -> crate::runtime::instruction::InsKind<'_> { crate::runtime::instruction::InsKind::Value(self) }

    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let size = env.stack.len();
        let ensure = match ENSURE_VALUE.get(size) {
            Some(ins) => ins.clone(), // shared for the usual stack sizes, so a call's value costs no allocation
            None => Arc::new(Base::EnsureValue(size)) as Arc<dyn Instruction>,
        };
        if let Some(call) = self.ins.as_dyn_any().downcast_ref::<FuncCall>() {
            // a call (the usual value): its expansion and the check run in one frame, not a frame for the call
            // inside one for this (a call is an ordinary instruction to the frame that runs it)
            return match call.exec(env, graph)? {
                Some(mut expansion) => {
                    expansion.push(ensure);
                    Ok(Some(expansion))
                },
                None => {
                    if env.stack.len() == size { env.stack.push(crate::runtime::Variable::val(crate::runtime::Val::Null)); }
                    Ok(None)
                },
            };
        }
        let mut instructions = Instructions::default();
        instructions.push(self.ins.clone());
        instructions.push(ensure);
        Ok(Some(instructions))
    }
}

impl ValueIns {
    /// Run this: what `exec` does, with a call that runs a shared list (see `FuncCall::step`) handing that list back
    /// with the check after it as one more (the process runs both as frames, the check's under the call's), so
    /// nothing is made for the call.
    pub fn step(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<CallStep, Error> {
        if let Some(call) = self.ins.as_dyn_any().downcast_ref::<FuncCall>() {
            let size = env.stack.len();
            return Ok(match call.step(env, graph)? {
                CallStep::Shared(code) => {
                    let ensure = match ENSURE_VALUE_LIST.get(size) {
                        Some(list) => list.clone(),
                        None => Arc::new(vec![Arc::new(Base::EnsureValue(size)) as Arc<dyn Instruction>]),
                    };
                    CallStep::Then(code, ensure)
                },
                CallStep::Then(code, after) => {
                    // (a call never hands back this, see FuncCall::step): its lists, then the check, as instructions
                    let mut instructions = Instructions::default();
                    instructions.push(Arc::new(Base::Run(code)));
                    instructions.push(Arc::new(Base::Run(after)));
                    instructions.push(ensure_value(size));
                    CallStep::Expand(Some(instructions))
                },
                CallStep::Expand(res) => CallStep::Expand(Self::ensured(res, size, env)),
            });
        }
        self.exec(env, graph).map(CallStep::Expand)
    }

    /// A call's instructions, then the check that it left a value (see `exec`).
    fn ensured(res: Option<Instructions>, size: usize, env: &mut ProcEnv) -> Option<Instructions> {
        match res {
            Some(mut expansion) => {
                expansion.push(ensure_value(size));
                Some(expansion)
            },
            None => {
                if env.stack.len() == size { env.stack.push(crate::runtime::Variable::val(crate::runtime::Val::Null)); }
                None
            },
        }
    }
}

/// The check that a value was left over this stack size (shared for the usual sizes).
fn ensure_value(size: usize) -> Arc<dyn Instruction> {
    match ENSURE_VALUE.get(size) {
        Some(ins) => ins.clone(),
        None => Arc::new(Base::EnsureValue(size)) as Arc<dyn Instruction>,
    }
}

lazy_static! {
    static ref ENSURE_VALUE: Vec<Arc<dyn Instruction>> = (0..64).map(|size| Arc::new(Base::EnsureValue(size)) as Arc<dyn Instruction>).collect();
    /// The same, each as a list a frame runs.
    static ref POP_UNTIL_LIST: Vec<Arc<Vec<Arc<dyn Instruction>>>> = (0..64).map(|size| Arc::new(vec![Arc::new(Base::PopUntilStackCount(size)) as Arc<dyn Instruction>])).collect();
    static ref ENSURE_VALUE_LIST: Vec<Arc<Vec<Arc<dyn Instruction>>>> = ENSURE_VALUE.iter().map(|ins| Arc::new(vec![ins.clone()])).collect();
}

/// The value of an expression that might leave nothing on the stack: a call (the function may return nothing)
/// or an await (the process may finish without a value). Anything else is returned as it is, at no extra cost.
pub fn value_of(ins: Arc<dyn Instruction>) -> Arc<dyn Instruction> {
    let any = ins.as_dyn_any();
    let last_may_be_empty = |ins: &Arc<dyn Instruction>| {
        let any = ins.as_dyn_any();
        any.downcast_ref::<FuncCall>().is_some() || matches!(any.downcast_ref::<Base>(), Some(Base::CtrlAwait))
    };
    let may_be_empty = any.downcast_ref::<FuncCall>().is_some()
        || any.downcast_ref::<Block>().is_some_and(|block| block.ins.last().is_some_and(last_may_be_empty));
    if may_be_empty { Arc::new(ValueIns { ins }) } else { ins }
}


#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use arcstr::literal;
    use crate::{model::Graph, runtime::{instructions::{block::Block, empty::EmptyIns, Base}, Runtime, Val}};

    #[test]
    fn empty() {
        let mut empty = Block::default();
        empty.ins.push_back(Arc::new(Base::Literal(Val::Bool(true))));
        empty.ins.push_back(Arc::new(Base::Literal(Val::Str(literal!("yo, dude")))));

        let mut graph = Graph::default();
        let res = Runtime::eval(&mut graph, Arc::new(EmptyIns { ins: Arc::new(empty) })).expect("expected pass");
        assert_eq!(res, Val::Void);
    }
}
