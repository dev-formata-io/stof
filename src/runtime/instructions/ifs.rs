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
use arcstr::ArcStr;
use imbl::Vector;
use serde::{Deserialize, Serialize};
use crate::runtime::instructions::unique_tag;
use crate::{model::Graph, runtime::{instruction::{Instruction, Instructions}, instructions::{Base, ConsumeStack}, proc::ProcEnv, Error}};


#[derive(Debug, Clone, Serialize, Deserialize, Default)]
/// If statement.
pub struct IfIns {
    pub if_test: Option<Arc<dyn Instruction>>,
    pub if_ins: Vector<Arc<dyn Instruction>>,
    pub el_ins: Vector<Arc<dyn Instruction>>, // place another if here for "else if"
}
#[typetag::serde(name = "IfIns")]
impl Instruction for IfIns {
    fn exec(&self, _env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        Ok(Some(self.expansion()))
    }

    fn expand_static(&self) -> Option<Vec<Arc<dyn Instruction>>> {
        Some(self.expansion().instructions.into())
    }
}
impl IfIns {
    /// What this always expands into, whatever the process and graph: a frame holds these in its place
    /// (see `Instruction::expand_static`).
    fn expansion(&self) -> Instructions {
        let mut instructions = Instructions::with_capacity(self.if_ins.len() + self.el_ins.len() + 6);
        if let Some(test) = &self.if_test {
            instructions.push(test.clone());
        }
        
        let if_tag: ArcStr = unique_tag();
        let else_tag: ArcStr = unique_tag();
        instructions.push(Arc::new(Base::CtrlForwardToIfNotTruthy(else_tag.clone(), ConsumeStack::Consume)));
        instructions.append(&self.if_ins);
        instructions.push(Arc::new(Base::CtrlForwardTo(if_tag.clone())));
        instructions.push(Arc::new(Base::Tag(else_tag)));
        instructions.append(&self.el_ins);
        instructions.push(Arc::new(Base::Tag(if_tag)));
        instructions
    }
}


#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use arcstr::literal;
    use crate::{model::Graph, runtime::{instructions::{ifs::IfIns, Base}, Runtime, Val}};

    #[test]
    fn if_true() {
        let mut ins = IfIns::default();
        ins.if_test = Some(Arc::new(Base::Literal(Val::Bool(true))));
        ins.if_ins.push_back(Arc::new(Base::Literal(Val::Str(literal!("a")))));
        ins.el_ins.push_back(Arc::new(Base::Literal(Val::Str(literal!("b")))));

        let mut graph = Graph::default();
        let res = Runtime::eval(&mut graph, Arc::new(ins)).expect("expected pass");
        assert_eq!(res, "a".into());
    }

    #[test]
    fn if_false() {
        let mut ins = IfIns::default();
        ins.if_test = Some(Arc::new(Base::Literal(Val::Bool(false))));
        ins.if_ins.push_back(Arc::new(Base::Literal(Val::Str(literal!("a")))));
        ins.el_ins.push_back(Arc::new(Base::Literal(Val::Str(literal!("b")))));

        let mut graph = Graph::default();
        let res = Runtime::eval(&mut graph, Arc::new(ins)).expect("expected pass");
        assert_eq!(res, "b".into());
    }
}
