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
use crate::{model::Graph, runtime::{instruction::{Instruction, Instructions}, instructions::{assign::SetFieldIns, block::Block, call::FuncCall, empty::{value_of, EmptyIns}, Base}, proc::ProcEnv, Error, Num, Val, Variable}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// The place an increment, decrement, or null assignment changes.
pub enum StepTarget {
    /// `x++`, `self.count++`: a variable or a field by path.
    Variable(ArcStr),
    /// `l[i]++`: the collection, then the key, are on the stack.
    Index,
    /// `self.customer(id).count++`: the object is on the stack.
    Field(ArcStr),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// `x++`, `x--`, `++x`, `--x` on a variable, field, or item holding a number: `x += 1` (or `x -= 1`) as an expression.
/// The postfix forms give the value before, the prefix forms the value after. What's before the place is evaluated
/// once (Ex. `l[i()]++` calls `i` once), as in a compound assignment.
pub struct StepIns {
    pub target: StepTarget,
    pub inc: bool,
    pub post: bool,
}
#[typetag::serde(name = "StepIns")]
impl Instruction for StepIns {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let place = StorePlace::take(&self.target, env)?;
        let mut instructions = Instructions::default();
        place.load(&mut instructions);
        instructions.push(Arc::new(StepValue { inc: self.inc, post: self.post }));
        instructions.push(Arc::new(StepStore { place }));
        Ok(Some(instructions))
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Pops the place's value (a number), then pushes what the expression gives (the value before or after), then the
/// new value (on top, for the store).
struct StepValue {
    inc: bool,
    post: bool,
}
#[typetag::serde(name = "StepValue")]
impl Instruction for StepValue {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let Some(current) = env.stack.pop() else { return Err(Error::StackError) };
        let before = current.get();
        if !matches!(before, Val::Num(_)) {
            let op = if self.inc { "++" } else { "--" };
            return Err(Error::Custom(format!("'{op}' needs a number, not {}", current.spec_type(graph).rt_type_of(graph)).into()));
        }
        let mut after = Variable::val(before.clone());
        if self.inc {
            after.add_val(Val::Num(Num::Int(1)), graph)?;
        } else {
            after.sub_val(Val::Num(Num::Int(1)), graph)?;
        }
        if self.post {
            env.stack.push(Variable::val(before));
        } else {
            env.stack.push(Variable::val(after.get()));
        }
        env.stack.push(after);
        Ok(None)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
enum StorePlace {
    Variable(ArcStr),
    Index(Variable, Variable),
    Field(Variable, ArcStr),
}

impl StorePlace {
    /// The place's place, with what's on the stack for it (the collection and key, or the object) popped.
    fn take(target: &StepTarget, env: &mut ProcEnv) -> Result<Self, Error> {
        Ok(match target {
            StepTarget::Variable(path) => Self::Variable(path.clone()),
            StepTarget::Index => {
                let Some(key) = env.stack.pop() else { return Err(Error::StackError) };
                let Some(collection) = env.stack.pop() else { return Err(Error::StackError) };
                Self::Index(collection, key)
            },
            StepTarget::Field(path) => {
                let Some(object) = env.stack.pop() else { return Err(Error::StackError) };
                Self::Field(object, path.clone())
            },
        })
    }

    /// Pushes the place's value (an item with its collection's `get`).
    fn load(&self, instructions: &mut Instructions) {
        match self {
            Self::Variable(path) => instructions.push(Arc::new(Base::LoadVariable(path.clone(), false, false))),
            Self::Index(collection, key) => {
                let mut get = Block::default();
                get.ins.push_back(Arc::new(Base::Variable(collection.clone())));
                get.ins.push_back(Arc::new(FuncCall {
                    func: None,
                    search: Some("get".into()),
                    stack: true,
                    as_ref: false,
                    cnull: false,
                    args: vector![Arc::new(Base::Variable(key.clone())) as Arc<dyn Instruction>],
                    oself: None,
                    site: Default::default(),
                }));
                instructions.push(value_of(Arc::new(get)));
            },
            Self::Field(object, path) => {
                instructions.push(Arc::new(Base::Variable(object.clone())));
                instructions.push(Arc::new(Base::LoadVariable(path.clone(), true, false)));
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Pops the new value and puts it in the place (an item with its collection's `set`, or a field on the object).
struct StepStore {
    place: StorePlace,
}
#[typetag::serde(name = "StepStore")]
impl Instruction for StepStore {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let Some(value) = env.stack.pop() else { return Err(Error::StackError) };
        let mut instructions = Instructions::default();
        match &self.place {
            StorePlace::Variable(path) => {
                instructions.push(Arc::new(Base::Variable(value)));
                instructions.push(Arc::new(Base::SetVariable(path.clone())));
            },
            StorePlace::Index(collection, key) => {
                let mut set = Block::default();
                set.ins.push_back(Arc::new(Base::Variable(collection.clone())));
                set.ins.push_back(Arc::new(FuncCall {
                    func: None,
                    search: Some("set".into()),
                    stack: true,
                    as_ref: false,
                    cnull: false,
                    args: vector![Arc::new(Base::Variable(key.clone())) as Arc<dyn Instruction>, Arc::new(Base::Variable(value)) as Arc<dyn Instruction>],
                    oself: None,
                    site: Default::default(),
                }));
                instructions.push(Arc::new(EmptyIns { ins: Arc::new(set) })); // what `set` returns isn't kept
            },
            StorePlace::Field(object, path) => {
                instructions.push(Arc::new(Base::Variable(object.clone())));
                instructions.push(Arc::new(Base::Variable(value)));
                instructions.push(Arc::new(SetFieldIns { path: path.clone() }));
            },
        }
        Ok(Some(instructions))
    }
}



#[derive(Debug, Clone, Serialize, Deserialize)]
/// `x ??= v` on a variable, field, or item: when it's null, `v` is evaluated and assigned (as `x = v`); otherwise `v`
/// isn't evaluated. Gives the place's value after, so `(groups[k] ??= []).push_back(x)` adds to the list in the map.
/// What's before the place is evaluated once.
pub struct NullAssignIns {
    pub target: StepTarget,
    pub value: Arc<dyn Instruction>,
}
#[typetag::serde(name = "NullAssignIns")]
impl Instruction for NullAssignIns {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let place = StorePlace::take(&self.target, env)?;
        let mut instructions = Instructions::default();
        place.load(&mut instructions);
        instructions.push(Arc::new(NullAssignValue { place, value: self.value.clone() }));
        Ok(Some(instructions))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Pops the place's value: keeps it when it isn't null, else assigns `v` and loads the place again (assigning stores a
/// copy of a collection, and the expression gives what's in the place).
struct NullAssignValue {
    place: StorePlace,
    value: Arc<dyn Instruction>,
}
#[typetag::serde(name = "NullAssignValue")]
impl Instruction for NullAssignValue {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let Some(current) = env.stack.pop() else { return Err(Error::StackError) };
        if !current.null() {
            env.stack.push(current);
            return Ok(None);
        }
        let mut instructions = Instructions::default();
        instructions.push(self.value.clone());
        instructions.push(Arc::new(StepStore { place: self.place.clone() }));
        self.place.load(&mut instructions);
        Ok(Some(instructions))
    }
}
