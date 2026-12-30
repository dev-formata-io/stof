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

//! What a sealed part holds, for its `memory` limit (see `Confine`): the per-call memory budget (`runtime::memory`)
//! starts over with each call, so code that keeps a little more every time it's called would fill the process's memory
//! without ever going over it.
//!
//! What a part holds is found by going through it (`footprint`), which takes as long as the part is large. So between
//! measurements its growth is counted as it happens (`Account`), and it's measured again once that's enough to matter.
//! Growth alone wouldn't do: a value a part returns, and its caller drops, would count against it forever.

use std::sync::atomic::{AtomicI64, Ordering};
use rustc_hash::FxHashSet;
use crate::{model::{Data, Field, Func, Graph, NodeRef}, runtime::{Prompt, Val}};


/// Heap cost of an object with nothing in it, and of a piece of data on one (a field, or a function) without its
/// value, for estimates (see tests/seal_memory.rs, which measures them).
const OBJECT_COST: usize = 650;
const DATA_COST: usize = 750;

/// Heap cost of an item in a list, a set, and a map (its key and value), without what those hold.
const LIST_COST: usize = 48;
const SET_COST: usize = 96;
const MAP_COST: usize = 176;

/// Heap cost of a function value that captured variables, and of each variable.
const CAPTURED_COST: usize = 330;
const VARIABLE_COST: usize = 160;

/// Heap cost of a compiled function per byte of its serialized form.
const FUNC_SCALE: usize = 5;


#[derive(Debug, Default)]
/// The memory a confined part uses: what it held when it was last measured, and its growth since. Shared by every
/// process running in the part.
pub struct Account {
    used: AtomicI64,
    /// Growth since the last measurement (without what was freed): how far off `used` may be.
    grown: AtomicI64,
    measured: std::sync::atomic::AtomicBool,
}
impl Account {
    /// The heap grew (or shrank) by this much while the part's code ran.
    pub fn add(&self, bytes: i64) {
        self.used.fetch_add(bytes, Ordering::Relaxed);
        if bytes > 0 { self.grown.fetch_add(bytes, Ordering::Relaxed); }
    }

    /// Is it over this limit, with what the code running now uses?
    pub fn over(&self, limit: usize) -> bool {
        self.used.load(Ordering::Relaxed) > limit as i64
    }

    /// The part is entered: measure what it holds if what's counted may be off by more than a little. False when it
    /// already holds more than the limit.
    pub fn enter(&self, limit: usize, graph: &Graph, holds: &[NodeRef]) -> bool {
        let stale = !self.measured.load(Ordering::Relaxed)
            || self.grown.load(Ordering::Relaxed) > (limit / 16) as i64
            || self.over(limit)
            || self.used.load(Ordering::Relaxed) < 0 // it freed what it was given
            || !crate::runtime::memory::counting(); // nothing counts growth: measured every time
        if stale {
            self.used.store(footprint(graph, holds, limit) as i64, Ordering::Relaxed);
            self.grown.store(0, Ordering::Relaxed);
            self.measured.store(true, Ordering::Relaxed);
        }
        !self.over(limit)
    }
}


/// About how much heap these objects (and everything under them) take, without the functions sealed in them (they
/// can't change). A value held twice counts twice. Stops soon after `limit`, so what's far over it costs no more to
/// measure.
pub fn footprint(graph: &Graph, holds: &[NodeRef], limit: usize) -> usize {
    let mut size = Footprint { graph, limit, bytes: 0 };
    let mut seen: FxHashSet<NodeRef> = FxHashSet::default();
    let mut pending: Vec<NodeRef> = holds.to_vec();
    while let Some(nref) = pending.pop() {
        if size.full() { break; }
        let Some(node) = nref.node(graph) else { continue };
        if !seen.insert(nref.clone()) { continue; }
        size.bytes += OBJECT_COST;
        for (name, value) in &node.attributes { size.bytes += name.len(); size.value(value, 0); }
        for dref in node.data.values() {
            if size.full() { break; }
            if let Some(data) = dref.data(graph) { size.data(&nref, data); }
        }
        pending.extend(node.children.iter().cloned());
    }
    size.bytes
}

struct Footprint<'a> {
    graph: &'a Graph,
    limit: usize,
    bytes: usize,
}
impl Footprint<'_> {
    fn full(&self) -> bool { self.bytes > self.limit }

    fn data(&mut self, node: &NodeRef, data: &Data) {
        let any = data.data.as_dyn_any();
        if let Some(field) = any.downcast_ref::<Field>() {
            self.bytes += DATA_COST + data.name.len();
            for (name, value) in &field.attributes { self.bytes += name.len(); self.value(value, 0); }
            self.value(&field.value.read(), 0);
        } else if any.is::<Func>() {
            if self.graph.is_sealed(node) { return; } // its code, there from the start
            self.bytes += DATA_COST + serialized(data).saturating_mul(FUNC_SCALE);
        } else {
            self.bytes += DATA_COST + serialized(data);
        }
    }

    /// What a value holds beyond the value itself.
    fn value(&mut self, value: &Val, depth: usize) {
        if self.full() { return; }
        if depth > 256 { self.bytes = self.limit.saturating_add(1); return; } // nothing real is nested this deeply
        match value {
            Val::Str(text) => self.bytes += text.len(),
            Val::Blob(bytes) => self.bytes += bytes.len(),
            Val::Prompt(prompt) => self.prompt(prompt, depth),
            Val::List(items) | Val::Tup(items) => for item in items.iter() {
                self.bytes += LIST_COST;
                self.value(&item.read(), depth + 1);
                if self.full() { return; }
            },
            Val::Set(items) => for item in items {
                self.bytes += SET_COST;
                self.value(&item.read(), depth + 1);
                if self.full() { return; }
            },
            Val::Map(items) => for (key, item) in items {
                self.bytes += MAP_COST;
                self.value(&key.read(), depth + 1);
                self.value(&item.read(), depth + 1);
                if self.full() { return; }
            },
            Val::Fn(func) => if let Some(captured) = &func.captured {
                self.bytes += CAPTURED_COST;
                for (name, var) in captured.iter() {
                    self.bytes += VARIABLE_COST + name.len();
                    self.value(&var.read(), depth + 1);
                    if self.full() { return; }
                }
            },
            _ => {},
        }
    }

    fn prompt(&mut self, prompt: &Prompt, depth: usize) {
        if self.full() { return; }
        if depth > 256 { self.bytes = self.limit.saturating_add(1); return; }
        self.bytes += VARIABLE_COST + prompt.text.len();
        for inner in prompt.prompts.iter() { self.prompt(inner, depth + 1); }
    }
}

fn serialized(data: &Data) -> usize {
    bincode::serialized_size(data).unwrap_or(0) as usize
}
