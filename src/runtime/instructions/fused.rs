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

//! A function's body as it runs: its instructions with a few common runs of them done as one (Ex. `i < 10`,
//! `let x = 0`, `i += 1`), each doing exactly what the run does, in the same order, and going the long way (the
//! instructions it stands for) whenever its quick way doesn't apply. Made when a function first runs (see
//! `Func::body`), never stored in documents.

use std::sync::Arc;
use arcstr::ArcStr;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, SELF_STR_KEYWORD, SUPER_STR_KEYWORD}, runtime::{table::name_bit, instruction::{InsKind, Instruction, Instructions}, instructions::{binary_in_place, binary_val, ops::Op, path, Base}, proc::ProcEnv, Error, Val, Variable}};


/// A function body's instructions as it runs them (see the module docs): field paths that keep what they find (see
/// `path::prepare`), runs of instructions done as one, and loops that go back to a known place.
pub fn prepare(code: Vec<Arc<dyn Instruction>>) -> Vec<Arc<dyn Instruction>> {
    let code = code.iter().map(path::prepare).collect::<Vec<_>>();
    let mut out: Vec<Arc<dyn Instruction>> = Vec::with_capacity(code.len());
    let mut index = 0;
    while index < code.len() {
        let rest = &code[index..];
        if let Some((fused, used)) = fuse(rest) {
            out.push(fused);
            index += used;
            // a comparison's value is already a bool: a Truthy after it changes nothing
            if comparison_last(&out) && code.get(index).is_some_and(|ins| matches!(base(ins), Some(Base::Truthy))) { index += 1; }
            continue;
        }
        out.push(local(&code[index]).unwrap_or_else(|| code[index].clone()));
        index += 1;
        if comparison_last(&out) && code.get(index).is_some_and(|ins| matches!(base(ins), Some(Base::Truthy))) { index += 1; }
    }
    // a loop's way back to its top, found once (the top's tag is behind it in this list)
    for at in 0..out.len() {
        let Some(Base::CtrlLoopBack(top_tag, _)) = base(&out[at]) else { continue; };
        let top = out[..at].iter().rposition(|ins| matches!(base(ins), Some(Base::Tag(tag)) if tag == top_tag));
        if let Some(top) = top {
            let back = Base::CtrlLoopBack(top_tag.clone(), match base(&out[at]) { Some(Base::CtrlLoopBack(_, again)) => again.clone(), _ => continue });
            out[at] = Arc::new(LoopBack { back, top });
        }
    }
    out
}

#[inline]
fn base(ins: &Arc<dyn Instruction>) -> Option<&Base> {
    match ins.kind() {
        InsKind::Base(base) => Some(base),
        _ => None,
    }
}

/// A plain variable name (not a path, self, super, or a type).
fn plain(name: &ArcStr) -> bool {
    !name.contains('.') && !name.starts_with('<') && name.as_str() != SELF_STR_KEYWORD.as_str() && name.as_str() != SUPER_STR_KEYWORD.as_str()
}

fn is_comparison(op: &Op) -> bool {
    matches!(op, Op::Less | Op::Greater | Op::LessOrEq | Op::GreaterOrEq | Op::Eq | Op::Neq)
}

/// Does the last instruction leave a comparison's value (always a bool)?
fn comparison_last(out: &[Arc<dyn Instruction>]) -> bool {
    let Some(last) = out.last() else { return false; };
    if let Some(fused) = last.as_dyn_any().downcast_ref::<LocalBinaryLit>() { return is_comparison(&fused.op); }
    matches!(base(last), Some(Base::BinaryLit(op, _)) | Some(Base::BinaryVar(op, _)) if is_comparison(op))
}

/// A plain-name load or assignment as an instruction that goes to the symbol table first (see LocalLoad, LocalSet).
fn local(ins: &Arc<dyn Instruction>) -> Option<Arc<dyn Instruction>> {
    match base(ins)? {
        Base::LoadVariable(name, false, by_ref) if plain(name) => Some(Arc::new(LocalLoad { name: name.clone(), bit: name_bit(name), by_ref: *by_ref })),
        Base::SetVariable(name) if !name.contains('.') => Some(Arc::new(LocalSet { name: name.clone(), bit: name_bit(name) })),
        _ => None,
    }
}

/// A run at the start of `code` done as one instruction, and how many it stands for.
fn fuse(code: &[Arc<dyn Instruction>]) -> Option<(Arc<dyn Instruction>, usize)> {
    let first = base(code.first()?)?;
    let second = code.get(1).and_then(base);
    match (first, second) {
        // x op= literal (Ex. i += 1): load, literal, op, set
        (Base::LoadVariable(name, false, false), Some(Base::Literal(rhs))) if plain(name) => {
            let op = match code.get(2).and_then(base) { Some(Base::AssignOp(op)) => op, _ => return None };
            match code.get(3).and_then(base) {
                Some(Base::SetVariable(set)) if set == name => {},
                _ => return None,
            }
            Some((Arc::new(LocalAssignLit { name: name.clone(), bit: name_bit(name), op: op.clone(), rhs: rhs.clone() }), 4))
        },
        // a local variable and a literal (Ex. i < 10, x == 'a')
        (Base::LoadShared(name), Some(Base::BinaryLit(op, rhs))) => {
            Some((Arc::new(LocalBinaryLit { name: name.clone(), bit: name_bit(name), op: op.clone(), rhs: rhs.clone() }), 2))
        },
        // let x = literal, const x = literal
        (Base::Literal(val), Some(Base::DeclareVar(name, vtype))) => {
            Some((Arc::new(DeclareLit { name: name.clone(), bit: name_bit(name), vtype: vtype.clone(), constant: false, val: val.clone() }), 2))
        },
        (Base::Literal(val), Some(Base::DeclareConstVar(name, vtype))) => {
            Some((Arc::new(DeclareLit { name: name.clone(), bit: name_bit(name), vtype: vtype.clone(), constant: true, val: val.clone() }), 2))
        },
        _ => None,
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// LoadShared(name) then BinaryLit(op, rhs): a local variable and a literal (Ex. `i < 10`).
pub struct LocalBinaryLit {
    pub name: ArcStr,
    /// The name's bit in a scope (see SymbolTable::get_by): made from the name, so only made here.
    pub(crate) bit: u64,
    pub op: Op,
    pub rhs: Val,
}
#[typetag::serde(name = "LocalBinaryLit")]
impl Instruction for LocalBinaryLit {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match env.table.get_by(self.name.as_str(), self.bit) {
            Some(var) => {
                let var = var.clone();
                env.stack.push(binary_val(&self.op, var, self.rhs.clone(), graph)?);
                Ok(None)
            },
            None => {
                // not a local variable (Ex. a field by that name): the long way
                let mut instructions = Instructions::with_capacity(2);
                instructions.push(Arc::new(Base::LoadVariable(self.name.clone(), false, false)));
                instructions.push(Arc::new(Base::BinaryLit(self.op.clone(), self.rhs.clone())));
                Ok(Some(instructions))
            },
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// LoadVariable(name), Literal(rhs), AssignOp(op), SetVariable(name): `x op= literal` on a local variable.
pub struct LocalAssignLit {
    pub name: ArcStr,
    /// The name's bit in a scope (see SymbolTable::get_by): made from the name, so only made here.
    pub(crate) bit: u64,
    pub op: Op,
    pub rhs: Val,
}
impl LocalAssignLit {
    fn long_way(&self) -> Instructions {
        let mut instructions = Instructions::with_capacity(4);
        instructions.push(Arc::new(Base::LoadVariable(self.name.clone(), false, false)));
        instructions.push(Arc::new(Base::Literal(self.rhs.clone())));
        instructions.push(Arc::new(Base::AssignOp(self.op.clone())));
        instructions.push(Arc::new(Base::SetVariable(self.name.clone())));
        instructions
    }
}
#[typetag::serde(name = "LocalAssignLit")]
impl Instruction for LocalAssignLit {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // the load (a local variable, else the long way), then the op as AssignOp does it
        let Some(lhs) = env.table.load_by(self.name.as_str(), self.bit, false) else { return Ok(Some(self.long_way())); };
        let var = binary_in_place(&self.op, lhs.resolved(), self.rhs.clone(), graph)?;
        // the set, as SetVariable does it for a plain name: the variable, else what SetVariable does next
        if env.table.set_by(&self.name, self.bit, &var, graph, Some(env.self_ptr()))? {
            return Ok(None);
        }
        env.stack.push(var);
        Base::SetVariable(self.name.clone()).exec(env, graph)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Literal(val) then DeclareVar or DeclareConstVar: `let x = 0`, `const name = 'a'`.
pub struct DeclareLit {
    pub name: ArcStr,
    /// The name's bit in a scope (see SymbolTable::get_by): made from the name, so only made here.
    pub(crate) bit: u64,
    pub vtype: Arc<crate::runtime::Type>,
    pub constant: bool,
    pub val: Val,
}
#[typetag::serde(name = "DeclareLit")]
impl Instruction for DeclareLit {
    fn exec(&self, env: &mut ProcEnv, _graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // the same checks as the declaration, with the literal left on the stack when one fails (as it would be)
        if !env.table.can_declare_by(&self.name, self.bit) {
            env.stack.push(Variable::val(self.val.clone()));
            return Err(Error::DeclareExisting);
        }
        if self.name.contains('.') || self.name == SELF_STR_KEYWORD || self.name == SUPER_STR_KEYWORD {
            env.stack.push(Variable::val(self.val.clone()));
            return Err(Error::DeclareInvalidName);
        }
        let mut var = Variable::val(self.val.clone());
        var.mutable = !self.constant;
        var.vtype = if self.vtype.empty() { None } else { Some(self.vtype.clone()) };
        env.table.declare_new_by(self.name.clone(), self.bit, var);
        Ok(None)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// A loop's CtrlLoopBack that knows where its top is in the list it's in (`top`, the top tag's position): the
/// process goes straight there when it's running that list (see `Instructions::exec_step`), else the long way.
pub struct LoopBack {
    pub back: Base,
    pub top: usize,
}
impl LoopBack {
    /// The loop's top tag.
    pub fn tag(&self) -> Option<&ArcStr> {
        match &self.back {
            Base::CtrlLoopBack(tag, _) => Some(tag),
            _ => None,
        }
    }
}
#[typetag::serde(name = "LoopBack")]
impl Instruction for LoopBack {
    fn kind(&self) -> InsKind<'_> { InsKind::LoopBack(self) }

    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        self.back.exec(env, graph)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// LoadVariable(name, false, by_ref) for a plain name (see `plain`): the local variable, else the long way (the
/// same instruction), without the name checks LoadVariable makes each time.
pub struct LocalLoad {
    pub name: ArcStr,
    /// The name's bit in a scope (see SymbolTable::get_by): made from the name, so only made here.
    pub(crate) bit: u64,
    pub by_ref: bool,
}
#[typetag::serde(name = "LocalLoad")]
impl Instruction for LocalLoad {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        if let Some(var) = env.table.load_by(self.name.as_str(), self.bit, self.by_ref) {
            env.stack.push(var);
            return Ok(None);
        }
        // a miss changes nothing: LoadVariable's own lookup misses too, then it does the rest
        Base::LoadVariable(self.name.clone(), false, self.by_ref).exec(env, graph)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// SetVariable(name) for a name without a path: the local variable, else the long way (the same instruction).
pub struct LocalSet {
    pub name: ArcStr,
    /// The name's bit in a scope (see SymbolTable::get_by): made from the name, so only made here.
    pub(crate) bit: u64,
}
#[typetag::serde(name = "LocalSet")]
impl Instruction for LocalSet {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // as SetVariable: the value from the stack into the local variable by this name, when there is one
        if let Some(var) = env.stack.pop() {
            if env.table.set_by(&self.name, self.bit, &var, graph, Some(env.self_ptr()))? {
                return Ok(None);
            }
            env.stack.push(var);
        }
        Base::SetVariable(self.name.clone()).exec(env, graph)
    }
}
