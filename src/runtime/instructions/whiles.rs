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

use std::sync::{Arc, OnceLock};
use arcstr::ArcStr;
use imbl::Vector;
use serde::{Deserialize, Serialize};
use crate::runtime::instructions::unique_tag;
use crate::{model::Graph, runtime::{instruction::{Instruction, Instructions}, instructions::{Base, PUSH_SYMBOL_SCOPE}, proc::ProcEnv, Error}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// While statement.
pub struct WhileIns {
    // optional custom tag for this loop
    pub tag: Option<ArcStr>,

    // the real stuff
    pub test: Arc<dyn Instruction>,
    pub ins: Vector<Arc<dyn Instruction>>,

    // added control flow stuff for flexibility
    pub declare: Option<Arc<dyn Instruction>>,
    pub inc: Option<Arc<dyn Instruction>>,

    /// What this loop runs, made the first time it's needed: it's the same every time (the loop's tags are its own,
    /// and the depths it ends at are kept on its entry when it starts, see LoopEntry). Never stored in documents.
    #[serde(skip)]
    pub expanded: OnceLock<Arc<Vec<Arc<dyn Instruction>>>>,
}
#[typetag::serde(name = "WhileIns")]
impl Instruction for WhileIns {
    fn exec(&self, _env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let mut instructions = Instructions::default();
        for ins in self.expansion().iter() { instructions.push(ins.clone()); }
        Ok(Some(instructions))
    }

    fn expand_static(&self) -> Option<Vec<Arc<dyn Instruction>>> {
        Some(self.expansion().as_ref().clone())
    }
}
impl WhileIns {
    /// What this loop always expands into, whatever the process and graph (see `Instruction::expand_static`).
    fn expansion(&self) -> &Arc<Vec<Arc<dyn Instruction>>> {
        self.expanded.get_or_init(|| {
            let tag: ArcStr = self.tag.clone().unwrap_or_else(unique_tag);
            let continue_tag: ArcStr = format!("{}_con", &tag).into();
            let break_tag: ArcStr = format!("{}_brk", &tag).into();
            let top_tag: ArcStr = unique_tag();
            let end_tag: ArcStr = unique_tag();
            // a labeled loop's tag is its label, which another loop can have too: its entry needs one of its own
            let entry_tag: ArcStr = if self.tag.is_some() { unique_tag() } else { tag.clone() };

            // one pass: the test, the body in its own scope, the end of the pass, and the increment
            let mut pass: Vec<Arc<dyn Instruction>> = Vec::with_capacity(self.ins.len() + 6);
            pass.push(self.test.clone());
            pass.push(Arc::new(Base::CtrlLoopTest(end_tag.clone())));
            pass.push(PUSH_SYMBOL_SCOPE.clone());
            pass.extend(self.ins.iter().cloned());
            pass.push(Arc::new(Base::Tag(continue_tag.clone())));
            pass.push(Arc::new(Base::LoopNext(entry_tag.clone())));
            if let Some(inc) = &self.inc { pass.push(inc.clone()); }

            let mut instructions: Vec<Arc<dyn Instruction>> = Vec::with_capacity(pass.len() + 8);
            instructions.push(Arc::new(Base::EnterLoop(entry_tag.clone(), break_tag.clone(), continue_tag)));
            if let Some(declare) = &self.declare { instructions.push(declare.clone()); }
            instructions.push(Arc::new(Base::Tag(top_tag.clone())));
            instructions.extend(pass.iter().cloned());
            instructions.push(Arc::new(Base::CtrlLoopBack(top_tag, Arc::new(pass))));
            instructions.push(Arc::new(Base::Tag(break_tag)));
            instructions.push(Arc::new(Base::Tag(end_tag)));
            instructions.push(Arc::new(Base::LoopExit(entry_tag)));
            Arc::new(instructions)
        })
    }
}


#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use arcstr::literal;
    use crate::{model::Graph, runtime::{instructions::{block::Block, ops::{Op, OpIns}, whiles::WhileIns, Base}, Num, Runtime, Type, Val}};


    #[test]
    fn for_range_loop() {
        let mut outer_block = Block::default();
        outer_block.ins.push_back(Arc::new(Base::Literal(Val::Num(Num::Int(0)))));
        outer_block.ins.push_back(Arc::new(Base::DeclareVar(literal!("total"), Type::Void.into())));

        let mut declare = Block::default();
        declare.ins.push_back(Arc::new(Base::Literal(Val::Num(Num::Int(0)))));
        declare.ins.push_back(Arc::new(Base::DeclareVar(literal!("i"), Type::Void.into())));

        let mut test_block = Block::default();
        test_block.ins.push_back(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(literal!("i"), false, false)),
            op: Op::Less,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(100)))),
        }));

        let mut inc_block = Block::default();
        inc_block.ins.push_back(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(literal!("i"), false, false)),
            op: Op::Add,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
        }));
        inc_block.ins.push_back(Arc::new(Base::SetVariable(literal!("i"))));

        // let total: int = 0; for (int i in 0..100) { total += 1; } total
        let mut while_loop = WhileIns {
            tag: None,
            test: Arc::new(test_block),
            ins: Default::default(),
            declare: Some(Arc::new(declare)),
            inc: Some(Arc::new(inc_block)),
            expanded: Default::default(),
        };
        //while_loop.ins.push_back(Arc::new(Base::CtrlForwardTo(literal!("continue"))));
        while_loop.ins.push_back(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(literal!("total"), false, false)),
            op: Op::Add,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
        }));
        while_loop.ins.push_back(Arc::new(Base::SetVariable(literal!("total"))));
        //while_loop.ins.push_back(Arc::new(Base::CtrlForwardTo(literal!("break"))));

        outer_block.ins.push_back(Arc::new(while_loop));
        outer_block.ins.push_back(Arc::new(Base::LoadVariable(literal!("total"), false, false))); // return

        // run
        let mut graph = Graph::default();
        let res = Runtime::eval(&mut graph, Arc::new(outer_block)).expect("expected pass");
        assert_eq!(res, 100.into());
    }


    #[test]
    /// Looping must not lose the process's entry: the first instruction it ran is how the test/main reporters
    /// identify which function finished.
    fn loop_keeps_execution_history() {
        use crate::runtime::{instruction::Instructions, proc::{ProcEnv, ProcRes}};

        let mut test_block = Block::default();
        test_block.ins.push_back(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(literal!("i"), false, false)),
            op: Op::Less,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(5)))),
        }));
        let mut declare = Block::default();
        declare.ins.push_back(Arc::new(Base::Literal(Val::Num(Num::Int(0)))));
        declare.ins.push_back(Arc::new(Base::DeclareVar(literal!("i"), Type::Void.into())));
        let mut inc_block = Block::default();
        inc_block.ins.push_back(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(literal!("i"), false, false)),
            op: Op::Add,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
        }));
        inc_block.ins.push_back(Arc::new(Base::SetVariable(literal!("i"))));
        let while_loop = WhileIns {
            tag: None,
            test: Arc::new(test_block),
            ins: Default::default(),
            declare: Some(Arc::new(declare)),
            inc: Some(Arc::new(inc_block)),
            expanded: Default::default(),
        };

        let marker = literal!("history_start");
        let mut instructions = Instructions::default();
        instructions.push(Arc::new(Base::Tag(marker.clone())));
        instructions.push(Arc::new(while_loop));

        let mut env = ProcEnv::default();
        let mut graph = Graph::default();
        env.self_stack.push(graph.ensure_main_root()); // as the runtime does for every process
        loop {
            match instructions.exec(&mut env, &mut graph, 0).expect("loop runs") {
                ProcRes::More => continue,
                _ => break,
            }
        }
        match instructions.entry.as_ref().and_then(|ins| ins.as_dyn_any().downcast_ref::<Base>().cloned()) {
            Some(Base::Tag(tag)) => assert_eq!(tag, marker),
            other => panic!("the process lost its entry after a loop: {:?}", other),
        }
    }
}
