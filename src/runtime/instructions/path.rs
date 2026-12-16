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

//! Field paths that keep what they found (Ex. `self.count`, `user.name`, `self.a.b.c`): a load or an assignment in a
//! function's body keeps the field (or object, or function) its path found for the next time it runs, while nothing
//! the lookup read has changed (see `model::shape`).
//!
//! What's kept is checked the same way as a kept call (see `model::shape::Witness`: the document, the shape count, and
//! the stamp of every object the lookup read), from the same start. Nothing is kept in confined code.

use std::sync::Arc;
use arcstr::ArcStr;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use crate::{model::{shape::{watch, Witness}, Field, Graph, NodeRef, SELF_STR_KEYWORD, SUPER_STR_KEYWORD}, runtime::{instruction::{Instruction, Instructions}, instructions::{find_path, load_found, set_found_field, Base, PathFound}, proc::ProcEnv, Error, Val, Variable}};


#[derive(Debug)]
/// A path's lookup, kept (see the module docs).
struct KeptPath {
    witness: Witness,
    start: NodeRef,
    found: PathFound,
}

#[derive(Debug, Default)]
/// The last lookup a path kept (empty for a copy: a copy of an instruction finds for itself).
pub struct PathKept(Mutex<Option<KeptPath>>);
impl Clone for PathKept {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl PathKept {
    /// What the path found the last time, if it still finds it from `start`.
    fn get(&self, graph: &Graph, start: &NodeRef) -> Option<PathFound> {
        let kept = self.0.lock();
        let kept = kept.as_ref()?;
        if &kept.start == start && kept.witness.holds(graph) {
            return Some(kept.found.clone());
        }
        None
    }

    /// Look the path up from `start` (see `find_path`), keeping what it finds if nothing changed while it looked.
    fn find(&self, graph: &mut Graph, name: &str, start: NodeRef) -> Option<PathFound> {
        let (found, watched) = watch(|| find_path(graph, name, Some(start.clone())));
        if let Some(found) = &found { self.keep(graph, watched, start, found.clone()); }
        found
    }

    /// The field a path from `start` finds (see `Field::field_from_path`), kept like `find`.
    fn find_field(&self, graph: &mut Graph, name: &str, start: NodeRef) -> Option<crate::model::DataRef> {
        let (found, watched) = watch(|| Field::field_from_path(graph, name, Some(start.clone())));
        if let Some(found) = &found { self.keep(graph, watched, start, PathFound::Field(found.clone())); }
        found
    }

    /// Keep what a lookup from `start` found, unless something changed while it looked (or a seal refused a change).
    fn keep(&self, graph: &Graph, watched: crate::model::shape::Watched, start: NodeRef, found: PathFound) {
        if graph.seals.violation.is_some() { return; }
        if let Some(witness) = watched.witness(graph, &[&start]) {
            *self.0.lock() = Some(KeptPath { witness, start, found });
        }
    }
}

/// Is what a kept lookup found still there to load (a field that holds an object that's gone isn't one a path finds)?
fn usable(graph: &Graph, found: &PathFound) -> bool {
    match found {
        PathFound::Field(dref) => graph.get_stof_data::<Field>(dref).is_some_and(|field| !field.value.dangling_obj(graph)),
        PathFound::Node(node) => graph.nodes.contains_key(node),
        PathFound::Func(_) => true,
    }
}

/// Where a path starts, for a path a function's body can keep: `self.rest` or `var.rest` (not super, a type, or a
/// path with one name). The first name and the rest.
fn split(name: &ArcStr) -> Option<(ArcStr, ArcStr)> {
    let (first, rest) = name.split_once('.')?;
    if rest.is_empty() || first.is_empty() || first.starts_with('<') || first == SUPER_STR_KEYWORD.as_str() || name.contains('<') {
        return None;
    }
    Some((first.into(), rest.into()))
}

/// Where a path from the process starts: self, or the object a local variable holds. None when it's neither (a
/// root path, a variable that isn't an object): the long way decides.
fn start_of(env: &ProcEnv, first: &str) -> Option<Option<NodeRef>> {
    if first == SELF_STR_KEYWORD.as_str() {
        Some(Some(env.self_ptr()))
    } else {
        env.table.get(first).map(|var| var.try_obj())
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// A load of a field path in a function's body (Ex. `self.count`, `user.name`): Base::LoadVariable, with what its
/// path found kept for the next load (see the module docs). Made by functions on their first call (see `prepare`),
/// never stored in documents.
pub struct FieldLoad {
    pub name: ArcStr,
    pub first: ArcStr,
    pub rest: ArcStr,
    pub by_ref: bool,
    #[serde(skip)]
    kept: PathKept,
}
#[typetag::serde(name = "FieldLoad")]
impl Instruction for FieldLoad {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // the same start as Base::LoadVariable (self, then a local variable); anything else the long way
        let start = match start_of(env, &self.first) {
            Some(Some(start)) => start,
            Some(None) => {
                // a variable that isn't an object has no fields
                env.stack.push(Variable::val(Val::Null));
                return Ok(None);
            },
            None => return Base::LoadVariable(self.name.clone(), false, self.by_ref).exec(env, graph),
        };
        let found = if !graph.confined.is_empty() {
            find_path(graph, &self.rest, Some(start))
        } else {
            match self.kept.get(graph, &start) {
                // a kept field (most loads): read once, if it's still one a path finds
                Some(PathFound::Field(dref)) => match graph.get_stof_data::<Field>(&dref) {
                    Some(field) if !field.value.dangling_obj(graph) && !field.is_private() && !self.by_ref => {
                        let loaded = graph.field_var(&dref, &field.value, false);
                        env.stack.push(loaded);
                        return Ok(None);
                    },
                    Some(field) if !field.value.dangling_obj(graph) => Some(PathFound::Field(dref)),
                    _ => self.kept.find(graph, &self.rest, start),
                },
                Some(found) if usable(graph, &found) => Some(found),
                _ => self.kept.find(graph, &self.rest, start),
            }
        };
        let loaded = match found {
            Some(found) => load_found(env, graph, &found, self.by_ref),
            None => Variable::val(Val::Null),
        };
        env.stack.push(loaded);
        Ok(None)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// An assignment to a field path in a function's body (Ex. `self.count = 1`, `user.name = 'x'`): Base::SetVariable,
/// with the field its path found kept for the next assignment (see the module docs). A path that finds no field (a
/// new field) goes the long way. Made by functions on their first call (see `prepare`), never stored in documents.
pub struct FieldSet {
    pub name: ArcStr,
    pub first: ArcStr,
    pub rest: ArcStr,
    #[serde(skip)]
    kept: PathKept,
}
#[typetag::serde(name = "FieldSet")]
impl Instruction for FieldSet {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        // a local variable by this name first, then self (as Base::SetVariable): only an object to start from
        let is_self = self.first.as_str() == SELF_STR_KEYWORD.as_str();
        let start = if is_self { Some(env.self_ptr()) } else { env.table.get(self.first.as_str()).and_then(|var| var.try_obj()) };
        let Some(start) = start else { return Base::SetVariable(self.name.clone()).exec(env, graph); };
        if !graph.confined.is_empty() { return Base::SetVariable(self.name.clone()).exec(env, graph); }

        // the same lookup as the long way: the whole path from self, or the rest from the variable's object
        let path = if is_self { &self.name } else { &self.rest };
        let found = match self.kept.get(graph, &start).filter(|found| usable(graph, found)) {
            Some(PathFound::Field(dref)) => Some(dref),
            _ => self.kept.find_field(graph, path, start.clone()),
        };
        let Some(field_ref) = found else { return Base::SetVariable(self.name.clone()).exec(env, graph); };
        let Some(var) = env.stack.pop() else { return Err(Error::StackError); };
        set_found_field(graph, &field_ref, &var, Some(if is_self { env.self_ptr() } else { start }))?;
        Ok(None)
    }
}

/// An instruction of a function's body as the function runs it: a load or an assignment of a field path that can
/// keep what it found (FieldLoad, FieldSet), else the same instruction.
pub fn prepare(ins: &Arc<dyn Instruction>) -> Arc<dyn Instruction> {
    if let Some(base) = ins.as_dyn_any().downcast_ref::<Base>() {
        match base {
            Base::LoadVariable(name, false, by_ref) => {
                if let Some((first, rest)) = split(name) {
                    return Arc::new(FieldLoad { name: name.clone(), first, rest, by_ref: *by_ref, kept: Default::default() });
                }
            },
            Base::SetVariable(name) => {
                if let Some((first, rest)) = split(name) {
                    return Arc::new(FieldSet { name: name.clone(), first, rest, kept: Default::default() });
                }
            },
            _ => {},
        }
    }
    ins.clone()
}
