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

use arcstr::ArcStr;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use imbl::vector;
use crate::{model::{Graph, SPath}, runtime::{instruction::{Instruction, Instructions}, instructions::{assign_path, block::Block, call::FuncCall, empty::EmptyIns, ops::Op, Base}, proc::ProcEnv, Error}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Set a field on an object value (Ex. `self.customer(id).type = x`).
/// Requires the object, then the value, on the stack.
/// Sets the field at `path` under the object, creating it if needed, like a normal field assignment.
pub struct SetFieldIns {
    pub path: ArcStr,
}
#[typetag::serde(name = "SetFieldIns")]
impl Instruction for SetFieldIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let Some(var) = env.stack.pop() else { return Err(Error::StackError) };
        let Some(target) = env.stack.pop() else { return Err(Error::StackError) };
        let Some(obj) = target.try_obj() else {
            return Err(Error::Custom(format!("cannot set '{}' on a non-object value ({})", self.path, target.spec_type(graph).rt_type_of(graph)).into()));
        };
        assign_path(graph, SPath::from(self.path.as_str()), Some(obj), var)?;
        Ok(None)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// What a compound assignment on a computed place changes (see CompoundAssignIns).
pub enum CompoundTarget {
    /// `x[k] op= v`: the collection, then the key, are on the stack.
    Index,
    /// `obj.field op= v` (Ex. `self.customer(id).count += 1`): the object is on the stack.
    Field(ArcStr),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// A compound assignment (`+=`, `-=`, ...) on an item or on a field of a computed object, as `x op= v` is on a
/// variable: what's before the place is evaluated once (Ex. `f()[i()] += 1` calls `f` and `i` once), then the
/// current value, then `v`, then the op (as `x op= v` does it), then the place is set (`set` for an item).
pub struct CompoundAssignIns {
    pub target: CompoundTarget,
    pub op: Op,
    pub value: Arc<dyn Instruction>,
}
#[typetag::serde(name = "CompoundAssignIns")]
impl Instruction for CompoundAssignIns {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let mut instructions = Instructions::default();
        match &self.target {
            CompoundTarget::Index => {
                let Some(key) = env.stack.pop() else { return Err(Error::StackError) };
                let Some(collection) = env.stack.pop() else { return Err(Error::StackError) };
                let key: Arc<dyn Instruction> = Arc::new(Base::Variable(key));
                // the new value: the item now, `v`, and the op
                let mut get = Block::default(); // the item now (null when there isn't one: an object's `get` may return nothing)
                get.ins.push_back(Arc::new(Base::Variable(collection.clone())));
                get.ins.push_back(Arc::new(FuncCall {
                    func: None,
                    search: Some("get".into()),
                    stack: true,
                    as_ref: false,
                    cnull: false,
                    args: vector![key.clone()],
                    oself: None,
                    site: Default::default(),
                }));
                let mut value = Block::default();
                value.ins.push_back(crate::runtime::instructions::empty::value_of(Arc::new(get)));
                value.ins.push_back(self.value.clone());
                value.ins.push_back(Arc::new(Base::AssignOp(self.op.clone())));
                // then set it in the item's place (what `set` returns isn't kept)
                let mut set = Block::default();
                set.ins.push_back(Arc::new(Base::Variable(collection)));
                set.ins.push_back(Arc::new(FuncCall {
                    func: None,
                    search: Some("set".into()),
                    stack: true,
                    as_ref: false,
                    cnull: false,
                    args: vector![key, Arc::new(value) as Arc<dyn Instruction>],
                    oself: None,
                    site: Default::default(),
                }));
                instructions.push(Arc::new(EmptyIns { ins: Arc::new(set) }));
            },
            CompoundTarget::Field(path) => {
                let Some(object) = env.stack.pop() else { return Err(Error::StackError) };
                instructions.push(Arc::new(Base::Variable(object.clone())));
                instructions.push(Arc::new(Base::Variable(object)));
                instructions.push(Arc::new(Base::LoadVariable(path.clone(), true, false)));
                instructions.push(self.value.clone());
                instructions.push(Arc::new(Base::AssignOp(self.op.clone())));
                instructions.push(Arc::new(SetFieldIns { path: path.clone() }));
            },
        }
        Ok(Some(instructions))
    }
}
