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

//! The shape of documents: a count that goes up whenever something changes that could change what a name finds (a
//! call's function, a path's object or field), so code can keep what it found and use it again while the count is
//! the same.
//!
//! It goes up for every change to an object or a piece of data (adding, removing, moving, or renaming one, its
//! attributes, a function's definition, a library), and for a field (or variable) whose value becomes, or stops being,
//! an object, a function, or data. It doesn't go up for other values changing (`self.count += 1`), which never change
//! what a name finds. The count is shared by every document (a change in one only costs the others a fresh lookup),
//! so what's kept is also keyed by the document it came from (`Graph::instance`).

use std::{cell::{Cell, RefCell}, sync::atomic::{AtomicU64, Ordering}};
use crate::{model::{Graph, NodeRef}, runtime::Val};


static SHAPE: AtomicU64 = AtomicU64::new(1);
static INSTANCES: AtomicU64 = AtomicU64::new(1);
static STAMPS: AtomicU64 = AtomicU64::new(1);


#[inline(always)]
/// A new stamp for an object that changed (see `Node::stamp`): never the same as any before it.
pub fn new_stamp() -> u64 {
    STAMPS.fetch_add(1, Ordering::Relaxed)
}


thread_local! {
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static RECORDED: RefCell<Vec<NodeRef>> = const { RefCell::new(Vec::new()) };
}

#[inline(always)]
/// An object was read by id (see `record`).
pub fn read_node(nref: &NodeRef) {
    if RECORDING.with(|on| on.get()) { RECORDED.with(|nodes| nodes.borrow_mut().push(nref.clone())); }
}

/// Record every object read by id while `f` runs (on this thread): what a lookup found depends only on those objects
/// (their stamps), on the shape count, and on where it started.
pub fn record<R>(f: impl FnOnce() -> R) -> (R, Vec<NodeRef>) {
    let was = RECORDING.with(|on| on.replace(true));
    let outer = RECORDED.with(|nodes| std::mem::take(&mut *nodes.borrow_mut()));
    let res = f();
    let mut nodes = RECORDED.with(|nodes| std::mem::replace(&mut *nodes.borrow_mut(), outer));
    RECORDING.with(|on| on.set(was));
    if was {
        // an outer recording sees these too
        RECORDED.with(|outer| outer.borrow_mut().extend(nodes.iter().cloned()));
    }
    nodes.sort_unstable();
    nodes.dedup();
    (res, nodes)
}


/// The stamp kept for an object a lookup read that wasn't there.
const MISSING: u64 = u64::MAX;

/// A lookup as it ran (see `watch`): the shape count when it started and every object it read by id.
pub(crate) struct Watched {
    shape: u64,
    nodes: Vec<NodeRef>,
}

/// Run a lookup, recording every object it reads by id (see `record`), to keep what it found (see `Witness`).
pub(crate) fn watch<R>(f: impl FnOnce() -> R) -> (R, Watched) {
    let shape = shape();
    let (res, nodes) = record(f);
    (res, Watched { shape, nodes })
}

impl Watched {
    /// What the lookup found holds while this is all the same: None when something that could change what a name
    /// finds changed while it ran (what it found may already be out of date). `also`: objects it depends on that it
    /// may not have read by id (Ex. where it started).
    pub(crate) fn witness(mut self, graph: &Graph, also: &[&NodeRef]) -> Option<Witness> {
        if shape() != self.shape { return None; }
        self.nodes.extend(also.iter().map(|nref| (*nref).clone()));
        self.nodes.sort_unstable();
        self.nodes.dedup();
        let nodes = self.nodes.into_iter().map(|nref| {
            let (stamp, anonymous) = graph.nodes.get(&nref).map_or((MISSING, false), |node| (node.stamp, node.name == node.id));
            (nref, stamp, anonymous)
        }).collect();
        Some(Witness { instance: graph.instance.0, shape: self.shape, nodes })
    }
}

#[derive(Debug)]
/// Why what a lookup found (a call's function, a path's field, a cast) can be used again: the document it ran in
/// (`Graph::instance`, new for every document and copy), the shape count, and the stamp of every object it read
/// (`MISSING` for one that wasn't there). Stamps are never stored and never reused, and an object that comes in by a
/// merge or a parse gets a new one, so a lookup kept before can't match an object that came in after, even one with
/// the same id. Every cache of a lookup keeps one of these (with its own key: where it started, from which `self`).
pub(crate) struct Witness {
    instance: u64,
    shape: u64,
    /// Each object read, its stamp then, and whether it's named by its id (Ex. `new {}`, see `holds_unless`).
    nodes: Vec<(NodeRef, u64, bool)>,
}
impl Witness {
    #[inline]
    /// Does the lookup find the same now: the same document and shape count, and every object it read the same?
    pub(crate) fn holds(&self, graph: &Graph) -> bool {
        self.holds_unless(graph, |_| false)
    }

    #[inline]
    /// `holds`, where an object named by its id that's gone since passes when `passed_over` says so (a lookup only
    /// looked over it: nothing looks one up by its id).
    pub(crate) fn holds_unless(&self, graph: &Graph, passed_over: impl Fn(&NodeRef) -> bool) -> bool {
        self.shape == shape() && self.instance == graph.instance.0
            && self.nodes.iter().all(|(nref, stamp, anonymous)| match graph.nodes.get(nref) {
                Some(node) => node.stamp == *stamp,
                None => *stamp == MISSING || (*anonymous && passed_over(nref)),
            })
    }
}


#[inline(always)]
/// The current shape count (see the module docs).
pub fn shape() -> u64 {
    SHAPE.load(Ordering::Acquire)
}

#[inline(always)]
/// Something changed that could change what a name finds: everything kept from before is looked up again.
pub fn shape_changed() {
    SHAPE.fetch_add(1, Ordering::AcqRel);
}

#[inline(always)]
/// Does this value take part in what a name finds (an object a path walks through, a function a field holds, data)?
pub fn shapes(val: &Val) -> bool {
    matches!(val, Val::Obj(_) | Val::Fn(_) | Val::Data(_))
}

#[inline(always)]
/// The part of a value that takes part in what a name finds: the object, function, or data it is (None for others).
pub fn shape_of(val: &Val) -> Option<Val> {
    if shapes(val) { Some(val.clone()) } else { None }
}

#[inline(always)]
/// A value changed from one whose shape was `before` (see `shape_of`) to `after`: the shape changed unless both are
/// the same object, function, or data, or neither is one.
pub fn value_changed(before: Option<Val>, after: &Val) {
    match before {
        None => if shapes(after) { shape_changed(); },
        Some(before) => if &before != after { shape_changed(); },
    }
}


#[derive(Debug, PartialEq, Eq)]
/// Which document this is, among every document in the process: a new number for each document, a copy included
/// (a copy shares instructions with the document it came from, and what they keep must not cross between them).
pub struct GraphInstance(pub u64);
fn next_instance() -> u64 {
    INSTANCES.fetch_add(1, Ordering::Relaxed)
}
impl Default for GraphInstance {
    fn default() -> Self {
        Self(next_instance())
    }
}
impl Clone for GraphInstance {
    fn clone(&self) -> Self {
        Self::default()
    }
}


/// A lock on a value to change it in place, that counts a change to the shape (see `value_changed`) when it's let go,
/// if the value was or becomes an object, a function, or data.
pub struct Shaped<G: std::ops::DerefMut<Target = Val>> {
    guard: G,
    before: Option<Val>,
}
impl<G: std::ops::DerefMut<Target = Val>> Shaped<G> {
    #[inline(always)]
    pub fn new(guard: G) -> Self {
        let before = shape_of(&guard);
        Self { guard, before }
    }
}
impl<G: std::ops::DerefMut<Target = Val>> std::ops::Deref for Shaped<G> {
    type Target = Val;
    #[inline(always)]
    fn deref(&self) -> &Val { &self.guard }
}
impl<G: std::ops::DerefMut<Target = Val>> std::ops::DerefMut for Shaped<G> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Val { &mut self.guard }
}
impl<G: std::ops::DerefMut<Target = Val>> Drop for Shaped<G> {
    #[inline(always)]
    fn drop(&mut self) {
        value_changed(self.before.take(), &self.guard);
    }
}
