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
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use crate::{model::{DataRef, Graph, NodeRef}, runtime::{Error, Val, ValRef, Variable}};


#[derive(Debug, Default, Clone, Serialize, Deserialize)]
/// Symbol table for a process.
pub struct SymbolTable {
    pub scopes: Vec<Scope>,

    /// The variable lists of scopes that ended, emptied, for new scopes to use (a call or a block makes a scope, and
    /// its first variable would otherwise allocate a list each time). Never copied or stored.
    #[serde(skip)]
    spare: SpareLists,
}

/// Emptied variable lists kept by a symbol table (see SymbolTable::spare): a copy of a table starts with none.
#[derive(Default)]
struct SpareLists(Vec<Vec<(ArcStr, Variable)>>);
impl Clone for SpareLists {
    fn clone(&self) -> Self { Self::default() }
}
impl std::fmt::Debug for SpareLists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("SpareLists") }
}

impl SymbolTable {
    #[inline(always)]
    /// The current scope, for a new variable: one with none yet takes the list a scope that ended had, when there is
    /// one (a scope without variables, Ex. most loop bodies, never takes one).
    fn scope_for_new(&mut self) -> &mut Scope {
        if self.scopes.is_empty() { self.push(); }
        let scope = self.scopes.last_mut().unwrap();
        if scope.variables.capacity() == 0 {
            if let Some(list) = self.spare.0.pop() { scope.variables = list; }
        }
        scope
    }

    #[inline(always)]
    /// Keep an ended scope's variable list for another scope (emptied: its variables are dropped here).
    fn keep_list(&mut self, mut list: Vec<(ArcStr, Variable)>) {
        // enough for the scopes a call and its blocks make at once, without holding much (a process's lists live as
        // long as it does)
        if list.capacity() == 0 || list.capacity() > 8 || self.spare.0.len() >= 16 { return; }
        list.clear();
        self.spare.0.push(list);
    }

    #[inline(always)]
    /// Push a new scope to this table.
    pub fn push(&mut self) {
        self.scopes.push(Scope::default());
    }

    #[inline(always)]
    /// Push a function scope: a boundary that lookups don't continue past (a function never sees its
    /// caller's variables).
    pub fn push_boundary(&mut self) {
        self.scopes.push(Scope { boundary: true, ..Default::default() });
    }

    #[inline(always)]
    /// Index of the first visible scope (the nearest function scope).
    fn visible_start(&self) -> usize {
        self.scopes.iter().rposition(|scope| scope.boundary).unwrap_or(0)
    }

    /// The variables an arrow function captures where it's evaluated: the ones visible from here, closest first, the
    /// same way `get` finds them (an arrow inside an arrow captures what the outer one captured). Only `names` when
    /// given (the names the arrow's body uses), otherwise all of them. The variables are put in boxes, so they and
    /// the arrow keep seeing the same value when either assigns to it (see Variable::box_up).
    pub fn capture(&mut self, names: Option<&[String]>) -> FxHashMap<String, Variable> {
        let start = self.visible_start();
        let mut vars = FxHashMap::default();
        match names {
            Some(names) => {
                for name in names {
                    for scope in self.scopes[start..].iter_mut().rev() {
                        if let Some(var) = scope.get_mut(name) {
                            var.box_up();
                            vars.insert(name.clone(), var.clone());
                            break;
                        }
                        if let Some(var) = scope.captured.as_ref().and_then(|captured| captured.get(name)) {
                            vars.insert(name.clone(), var.clone());
                            break;
                        }
                    }
                }
            },
            None => {
                // outermost first, so closer ones replace farther ones (a scope's own variables replace what it captured)
                for scope in &mut self.scopes[start..] {
                    if let Some(captured) = &scope.captured {
                        for (name, var) in captured.iter() {
                            vars.insert(name.clone(), var.clone());
                        }
                    }
                    for (name, var) in scope.variables.iter_mut() {
                        var.box_up();
                        vars.insert(name.to_string(), var.clone());
                    }
                }
            },
        }
        vars
    }

    /// Push a scope for an arrow function call, with the variables it captured where it was evaluated. They're
    /// looked up right after the arrow's own variables and before the caller's (lexical, like closures elsewhere): a
    /// caller's variable with the same name doesn't change what the arrow means. The caller's variables are still
    /// visible after those, so an arrow can call itself by the name it's assigned to (Ex. a recursive `const fact`).
    pub fn push_captured(&mut self, captured: Option<Arc<FxHashMap<String, Variable>>>) {
        self.scopes.push(Scope { captured, ..Default::default() });
    }

    #[inline(always)]
    /// Clear this table.
    pub fn clear(&mut self) {
        self.scopes.clear();
    }

    #[inline(always)]
    /// Pop a scope from this table.
    /// Returns the values of its `using` variables that still need dropping (objects, functions, data),
    /// last declared first. The caller drops them (see Base::using_drops).
    pub fn pop(&mut self) -> Vec<Val> {
        match self.scopes.pop() {
            Some(mut scope) => {
                let owned = scope.owned();
                let list = std::mem::take(&mut scope.variables);
                drop(scope);
                self.keep_list(list);
                owned
            },
            None => Vec::new(),
        }
    }

    /// Mark a variable in the current scope as `using`: dropped when this scope ends.
    pub fn mark_using(&mut self, name: impl AsRef<str>) {
        if let Some(scope) = self.scopes.last_mut() {
            if scope.has(name.as_ref()) {
                scope.using.push(name.as_ref().to_string());
            }
        }
    }

    /// Take every `using` value in every scope (innermost first), leaving the variables in place.
    /// Used when a process fails with an uncaught error, so its scopes are never popped.
    pub fn take_all_using(&mut self) -> Vec<Val> {
        let mut vals = Vec::new();
        for scope in self.scopes.iter_mut().rev() {
            vals.append(&mut scope.owned());
            scope.using.clear();
        }
        vals
    }

    /// Forget `using` marks without dropping anything (Ex. a spawned process's copy of its parent's table:
    /// the parent still owns those values).
    pub fn disown_using(&mut self) {
        for scope in &mut self.scopes {
            scope.using.clear();
        }
    }

    #[inline(always)]
    /// Can declare variable in the current scope?
    /// True if the name doesn't collide with a current var in the scope.
    pub fn can_declare(&self, name: impl AsRef<str>) -> bool {
        self.scopes.is_empty() || !self.scopes.last().unwrap().has(name)
    }

    #[inline(always)]
    /// `can_declare`, given the name's bit (see name_bit).
    pub(crate) fn can_declare_by(&self, name: &str, bit: u64) -> bool {
        self.scopes.last().is_none_or(|scope| scope.index_with(name, bit).is_none())
    }

    #[inline]
    /// Insert a variable into this scope.
    /// Will create a new scope if one doesn't exist.
    pub fn insert(&mut self, name: impl Into<ArcStr>, var: Variable) {
        self.scope_for_new().insert(name, var);
    }

    #[inline]
    /// Declare a variable in the current scope that has no variable by this name (Ex. a call's parameters, in the
    /// scope the call just made): `insert` without looking for one to replace.
    pub fn declare_new(&mut self, name: ArcStr, var: Variable) {
        let bit = name_bit(&name);
        self.declare_new_by(name, bit, var);
    }

    #[inline]
    /// `declare_new`, given the name's bit (see name_bit).
    pub(crate) fn declare_new_by(&mut self, name: ArcStr, bit: u64, var: Variable) {
        let scope = self.scope_for_new();
        scope.names |= bit;
        scope.variables.push((name, var.settled()));
    }

    /// Remove a variable from this symbol table.
    /// Will only drop one if multiple exist (closest).
    pub fn drop_var(&mut self, name: impl AsRef<str>) -> Option<Variable> {
        let name = name.as_ref();
        let bit = name_bit(name);
        for scope in self.scopes.iter_mut().rev() {
            if let Some(index) = scope.index_with(name, bit) {
                return Some(scope.variables.remove(index).1);
            }
            if scope.boundary { break; }
        }
        None
    }

    /// Get a variable from this symbol table.
    /// Will find the closest if it exists.
    pub fn get(&self, name: impl AsRef<str>) -> Option<&Variable> {
        let name = name.as_ref();
        self.get_by(name, name_bit(name))
    }

    #[inline]
    /// `get`, given the name's bit (see name_bit).
    pub(crate) fn get_by(&self, name: &str, bit: u64) -> Option<&Variable> {
        // innermost first, up to and including the nearest function scope (see visible_start)
        for scope in self.scopes.iter().rev() {
            if let Some(index) = scope.index_with(name, bit) {
                return Some(&scope.variables[index].1);
            }
            // an arrow call's scope: what the arrow captured, before the caller's variables
            if let Some(var) = scope.captured.as_ref().and_then(|captured| captured.get(name)) {
                return Some(var);
            }
            if scope.boundary { break; }
        }
        None
    }

    /// Load a variable onto the stack (see Variable::load): the closest by this name, or what an arrow captured.
    /// A reference (`&x`) moves a value the variable holds itself into a shared cell, so it needs the variable mutably.
    pub fn load(&mut self, name: impl AsRef<str>, by_ref: bool) -> Option<Variable> {
        let name = name.as_ref();
        self.load_by(name, name_bit(name), by_ref)
    }

    #[inline]
    /// `load`, given the name's bit (see name_bit).
    pub(crate) fn load_by(&mut self, name: &str, bit: u64, by_ref: bool) -> Option<Variable> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(index) = scope.index_with(name, bit) {
                return Some(scope.variables[index].1.load(by_ref));
            }
            // an arrow call's scope: what the arrow captured (always in shared cells), before the caller's variables
            if let Some(var) = scope.captured.as_ref().and_then(|captured| captured.get(name)) {
                return Some(var.stack_var(by_ref));
            }
            if scope.boundary { break; }
        }
        None
    }

    /// A variable's shared cell (Ex. a method's receiver, which library functions can change in place), moving a
    /// value the variable holds itself into one first.
    pub fn share(&mut self, name: impl AsRef<str>) -> Option<ValRef<Val>> {
        let name = name.as_ref();
        let bit = name_bit(name);
        for scope in self.scopes.iter_mut().rev() {
            if let Some(index) = scope.index_with(name, bit) {
                return Some(scope.variables[index].1.share());
            }
            if let Some(var) = scope.captured.as_ref().and_then(|captured| captured.get(name)) {
                return Some(var.cell());
            }
            if scope.boundary { break; }
        }
        None
    }

    /// Set an existing variable in this symbol table.
    /// Will return an error if the var exists but is const.
    pub fn set(&mut self, name: impl AsRef<str>, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<bool, Error> {
        let name = name.as_ref();
        self.set_by(name, name_bit(name), var, graph, context)
    }

    #[inline]
    /// `set`, given the name's bit (see name_bit).
    pub(crate) fn set_by(&mut self, name: &str, bit: u64, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<bool, Error> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(index) = scope.index_with(name, bit) {
                scope.variables[index].1.set(var, graph, context)?;
                return Ok(true);
            }
            // a variable an arrow captured (before the caller's): written in place, so the variable it came from
            // sees it too
            if let Some(captured) = scope.captured.as_ref().and_then(|captured| captured.get(name)) {
                captured.set_shared(var, graph, context)?;
                return Ok(true);
            }
            if scope.boundary { break; }
        }
        Ok(false)
    }

    #[inline]
    /// Garbage collect variables in this symbol table that reference a node.
    pub fn gc_node(&mut self, node: &NodeRef) {
        for scope in &mut self.scopes {
            scope.gc_node(node);
        }
    }

    #[inline]
    /// Garbage collect variables in this symbol table that reference data.
    pub fn gc_data(&mut self, data: &DataRef) {
        for scope in &mut self.scopes {
            scope.gc_data(data);
        }
    }
}


#[derive(Debug, Default, Clone, Serialize, Deserialize)]
/// Symbol table scope.
pub struct Scope {
    /// A scope holds few variables: a short list, searched newest first, sharing each declaration's name.
    variables: Vec<(ArcStr, Variable)>,

    /// Function scope: lookups stop here (no dynamic scoping into the caller).
    #[serde(default)]
    pub boundary: bool,

    /// Names of `using` variables in this scope, in declaration order: dropped when the scope ends.
    #[serde(default)]
    pub using: Vec<String>,

    /// An arrow function call's scope: the variables the arrow captured where it was evaluated.
    #[serde(skip)]
    pub captured: Option<Arc<FxHashMap<String, Variable>>>,

    /// A bit for each name this scope has had a variable by (see name_bit): a lookup skips a scope without the
    /// name's bit (it has no variable by that name). Only ever gains bits, so it never misses one; a scope read
    /// from a document starts with every bit.
    #[serde(skip, default = "every_name")]
    names: u64,
}

fn every_name() -> u64 { u64::MAX }

#[inline(always)]
/// A name's bit in Scope::names: from its length and three of its bytes (names that differ can share one; the
/// list is still searched by name).
pub(crate) fn name_bit(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let len = bytes.len();
    if len == 0 { return 1; }
    let hash = (len as u32).wrapping_mul(0x9E37_79B9)
        ^ (bytes[0] as u32).wrapping_mul(0x85EB_CA6B)
        ^ (bytes[len - 1] as u32).wrapping_mul(0xC2B2_AE35)
        ^ (bytes[len / 2] as u32).wrapping_mul(0x27D4_EB2F);
    1u64 << ((hash ^ (hash >> 15) ^ (hash >> 27)) & 63)
}

#[inline(always)]
/// The same name (a shared name is the same text: compare its address before its bytes).
fn same_name(held: &ArcStr, name: &str) -> bool {
    held.len() == name.len() && (held.as_ptr() == name.as_ptr() || held.as_bytes() == name.as_bytes())
}
impl Scope {
    /// Values of this scope's `using` variables that hold something droppable, last declared first.
    /// A variable that was already dropped (or removed) is skipped.
    fn owned(&self) -> Vec<Val> {
        let mut vals = Vec::new();
        for name in self.using.iter().rev() {
            if let Some(var) = self.get(name) {
                let val = var.get();
                match &val {
                    Val::Obj(_) | Val::Fn(_) | Val::Data(_) => vals.push(val),
                    _ => {}
                }
            }
        }
        vals
    }

    #[inline(always)]
    /// Has a variable with this name?
    pub fn has(&self, name: impl AsRef<str>) -> bool {
        self.index(name.as_ref()).is_some()
    }

    #[inline(always)]
    /// Where a variable with this name is in this scope.
    fn index(&self, name: &str) -> Option<usize> {
        self.index_with(name, name_bit(name))
    }

    #[inline(always)]
    /// Where a variable with this name is in this scope, given the name's bit (see Scope::names).
    fn index_with(&self, name: &str, bit: u64) -> Option<usize> {
        if self.names & bit == 0 { return None; }
        self.variables.iter().rposition(|(held, _)| same_name(held, name))
    }
    
    #[inline(always)]
    /// Insert a variable.
    pub fn insert(&mut self, name: impl Into<ArcStr>, var: Variable) {
        let name = name.into();
        let var = var.settled();
        self.names |= name_bit(&name);
        match self.index(&name) {
            Some(index) => self.variables[index].1 = var,
            None => self.variables.push((name, var)),
        }
    }

    #[inline(always)]
    /// Remove a variable.
    pub fn remove(&mut self, name: impl AsRef<str>) -> Option<Variable> {
        let index = self.index(name.as_ref())?;
        Some(self.variables.remove(index).1)
    }

    #[inline(always)]
    /// Get a variable.
    pub fn get(&self, name: impl AsRef<str>) -> Option<&Variable> {
        let index = self.index(name.as_ref())?;
        Some(&self.variables[index].1)
    }

    #[inline(always)]
    /// Get a mutable variable.
    pub fn get_mut(&mut self, name: impl AsRef<str>) -> Option<&mut Variable> {
        let index = self.index(name.as_ref())?;
        Some(&mut self.variables[index].1)
    }

    #[inline]
    /// Set a variable.
    pub fn set(&mut self, name: impl AsRef<str>, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<bool, Error> {
        if let Some(svar) = self.get_mut(name) {
            svar.set(var, graph, context)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Garbage collect variables in this symbol table that reference a node.
    pub fn gc_node(&mut self, node: &NodeRef) {
        self.variables.retain(|(_, var)| var.try_obj().as_ref() != Some(node));
    }

    /// Garbage collect variables in this symbol table that reference data.
    pub fn gc_data(&mut self, data: &DataRef) {
        self.variables.retain(|(_, var)| !var.is_data_ref(data));
    }
}
