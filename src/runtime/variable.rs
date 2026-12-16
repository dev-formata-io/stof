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

use std::{ops::{Deref, DerefMut}, sync::Arc};
use crate::runtime::FnRef;
use arcstr::ArcStr;
use serde::{Deserialize, Serialize};
use parking_lot::{ArcRwLockReadGuard, ArcRwLockWriteGuard, RawRwLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use crate::runtime::{Item, Slot};
use crate::model::shape::Shaped;
use crate::{model::{DataRef, Graph, NodeRef, SId}, runtime::{Error, Type, Val, ValRef, value::HOLDS_ITSELF}};


/// Where a variable's value lives.
///
/// A value only one variable holds (a number, a string, a temporary from an op) is kept in the variable itself and
/// copied when it moves, so it never allocates. A value others can hold too gets a shared cell: a list, map, set,
/// tuple, or prompt (shared when a variable takes one), a field's value (paths, references, and hosts reach it),
/// and a value behind a reference (`&x`) or captured by an arrow function.
#[derive(Debug, Clone)]
pub enum Cell {
    /// Held only by this variable.
    Inline(Val),
    /// Held by this variable and possibly others (and whether it's by reference).
    Shared(ValRef<Val>),
    /// The variable itself is shared, with an arrow function that captured it or a reference (`&x`): one box, held by
    /// each, with the variable's current cell in it. Assigning replaces the cell in the box, so every holder sees the
    /// new value, and a value taken out before (Ex. a list another variable holds) is left alone, as in most
    /// languages. The flag: this handle is a reference.
    Boxed(Arc<RwLock<ValRef<Val>>>, bool),
    /// A reference to a collection's item (`&list[i]`, `&map[k]`): its place in the collection, so assigning through
    /// the reference puts a new item there, and assigning the item changes what the reference sees.
    Slot(Arc<Slot>),
}
impl Serialize for Cell {
    /// Written as a shared cell is (the value, and whether it's by reference), so documents compiled before cells
    /// existed load the same.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTupleStruct;
        match self {
            Self::Shared(cell) => cell.serialize(serializer),
            Self::Boxed(held, by_ref) => {
                let cell = held.read().clone();
                let val = cell.read();
                let mut state = serializer.serialize_tuple_struct("ValRef", 2)?;
                state.serialize_field(&*val)?;
                state.serialize_field(by_ref)?;
                state.end()
            },
            Self::Slot(slot) => {
                let val = slot.item().map(|item| item.get()).unwrap_or_default();
                let mut state = serializer.serialize_tuple_struct("ValRef", 2)?;
                state.serialize_field(&val)?;
                state.serialize_field(&true)?;
                state.end()
            },
            Self::Inline(val) => {
                let mut state = serializer.serialize_tuple_struct("ValRef", 2)?;
                state.serialize_field(val)?;
                state.serialize_field(&false)?;
                state.end()
            },
        }
    }
}
impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::Shared(ValRef::deserialize(deserializer)?))
    }
}

/// A variable's value, read: the value itself, or a read lock on its shared cell.
pub enum ValRead<'a> {
    Inline(&'a Val),
    Shared(RwLockReadGuard<'a, Val>),
    Boxed(ArcRwLockReadGuard<RawRwLock, Val>),
    /// A copy (Ex. a plain value in a collection, read through a reference to its place).
    Owned(Val),
}
impl Deref for ValRead<'_> {
    type Target = Val;
    #[inline(always)]
    fn deref(&self) -> &Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
            Self::Boxed(guard) => guard,
            Self::Owned(val) => val,
        }
    }
}

/// A variable's value, to change in place: the value itself, or a write lock on its shared cell.
pub enum ValWrite<'a> {
    Inline(&'a mut Val),
    Shared(Shaped<RwLockWriteGuard<'a, Val>>),
    Boxed(Shaped<ArcRwLockWriteGuard<RawRwLock, Val>>),
}
impl Deref for ValWrite<'_> {
    type Target = Val;
    #[inline(always)]
    fn deref(&self) -> &Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
            Self::Boxed(guard) => guard,
        }
    }
}
impl DerefMut for ValWrite<'_> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
            Self::Boxed(guard) => guard,
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Variable.
/// Used in symbol tables and for fields.
pub struct Variable {
    #[serde(rename = "val")]
    cell: Cell, // reached through read, write, get, and the cell methods
    pub mutable: bool,
    pub vtype: Option<Arc<Type>>, // shared: most variables have none, and a declared one is the same for every run
}
impl Variable {
    /// Create a new variable, with its value in a shared cell (Ex. a field's).
    pub fn new(graph: &Graph, mutable: bool, val: Val, typed: bool) -> Self {
        let mut var = Self {
            mutable,
            cell: Cell::Shared(ValRef::new(val)),
            vtype: None,
        };
        if typed {
            var.vtype = Some(var.spec_type(graph).into());
        }
        var
    }

    /// Create a new val variable: a value type held by itself, a collection in a shared cell.
    /// Shorthand for some stack situations.
    pub fn val(val: Val) -> Self {
        let cell = if val.val_type() { Cell::Inline(val) } else { Cell::Shared(ValRef::new(val)) };
        Self {
            mutable: true,
            cell,
            vtype: None,
        }
    }

    /// A variable for a collection's item, as loading it does: a copy of a plain value, or the item's shared cell.
    pub fn from_item(item: Item) -> Self {
        match item {
            Item::Inline(val) => Self::val(val),
            Item::Shared(cell) => Self::refval(cell),
        }
    }

    /// A reference to a collection's item: its place in the collection (see Slot).
    pub fn slot(slot: Slot) -> Self {
        Self {
            mutable: true,
            cell: Cell::Slot(Arc::new(slot)),
            vtype: None,
        }
    }

    /// This variable, with a reference to a collection's item (see Slot) replaced by the item itself: its value, or
    /// its cell for a collection. An operation that changes a collection takes its arguments this way before it
    /// locks the collection, since reading a reference into it then would wait on that lock.
    #[inline(always)]
    pub fn resolved(self) -> Self {
        if let Cell::Slot(_) = &self.cell { self.resolve_slot() } else { self }
    }

    #[cold]
    #[inline(never)]
    fn resolve_slot(self) -> Self {
        let Cell::Slot(slot) = &self.cell else { return self; };
        let mut var = Self::from_item(slot.item().unwrap_or(Item::Inline(Val::Null)));
        var.mutable = self.mutable;
        var.vtype = self.vtype;
        var
    }

    /// The item this value makes when it's assigned to one (`list[i] = v`, `map[k] = v`): a copy, as a variable takes
    /// when it's assigned, so a list given this way isn't shared with the collection; a reference stays a reference.
    pub fn assigned_item(self) -> Item {
        if self.by_ref() { self.into_item() } else { Item::new(self.get()) }
    }

    #[inline]
    /// Is this a reference to a collection's item (see Slot)?
    pub fn is_slot(&self) -> bool {
        matches!(self.cell, Cell::Slot(_))
    }

    /// Replace this variable's value in place, without its type or constness (Ex. `swap`): a reference to an item
    /// puts a new item in its place, anything else writes its cell.
    pub fn replace(&mut self, val: Val) -> Result<(), Error> {
        match &self.cell {
            Cell::Slot(slot) => slot.assign(val).map_err(|error| Error::Custom(error.into())),
            _ => { *self.write() = val; Ok(()) },
        }
    }

    /// Create a new refval variable.
    pub fn refval(val: ValRef<Val>) -> Self {
        Self {
            mutable: true,
            cell: Cell::Shared(val),
            vtype: None,
        }
    }

    /// Is this variable value by reference?
    pub fn by_ref(&self) -> bool {
        match &self.cell {
            Cell::Shared(cell) => cell.1,
            Cell::Boxed(_, by_ref) => *by_ref,
            Cell::Slot(_) => true,
            Cell::Inline(_) => false,
        }
    }

    #[inline]
    /// Is this variable's value in a cell others can hold (shared, or in a box)?
    pub fn is_shared(&self) -> bool {
        !matches!(self.cell, Cell::Inline(_))
    }

    #[inline]
    /// Is this variable shared itself (in a box, with an arrow that captured it or a reference)?
    pub fn is_boxed(&self) -> bool {
        matches!(self.cell, Cell::Boxed(..))
    }

    /// The cell holding this variable's value now, if it's in one.
    fn current_cell(&self) -> Option<ValRef<Val>> {
        match &self.cell {
            Cell::Inline(_) => None,
            Cell::Shared(cell) => Some(cell.clone()),
            Cell::Boxed(held, _) => Some(held.read().clone()),
            Cell::Slot(slot) => slot.item().and_then(|item| item.cell().cloned()),
        }
    }

    /// The shared cell holding this variable's value (Ex. a method's receiver, which a library function can change in
    /// place), moving its value into one first if it's held here.
    pub fn share(&mut self) -> ValRef<Val> {
        if let Cell::Slot(slot) = &self.cell {
            // the item's cell, so a change in place reaches the collection (a place that's gone has a null of its own)
            return slot.share().unwrap_or_else(|| ValRef::new(Val::Null));
        }
        if let Cell::Inline(val) = &mut self.cell {
            let val = std::mem::take(val);
            self.cell = Cell::Shared(ValRef::new(val));
        }
        self.current_cell().expect("a shared cell")
    }

    /// Share this variable itself (Ex. with an arrow that captures it, or a reference to it): its cell goes in a box
    /// that every holder shares, so an assignment from any of them is seen by all. A reference to a field's value
    /// (a shared cell by reference) stays as it is: assigning through it writes the field's value.
    pub fn box_up(&mut self) {
        let cell = match &mut self.cell {
            Cell::Boxed(..) | Cell::Slot(_) => return,
            Cell::Shared(cell) if cell.1 => return,
            Cell::Shared(cell) => cell.clone(),
            Cell::Inline(val) => ValRef::new(std::mem::take(val)),
        };
        self.cell = Cell::Boxed(Arc::new(RwLock::new(cell)), false);
    }

    /// This variable, with its value in a shared cell (see `share`), not a box (Ex. a field's value).
    pub fn into_shared(mut self) -> Self {
        let by_ref = self.by_ref();
        let mut cell = self.share();
        cell.1 = by_ref;
        self.cell = Cell::Shared(cell);
        self
    }

    /// This variable as a scope keeps it: a collection (Ex. one an op made in place) in a shared cell, so loading the
    /// variable shares it, as collections are.
    pub fn settled(mut self) -> Self {
        if let Cell::Inline(val) = &self.cell {
            if !val.val_type() { self.share(); }
        }
        self
    }

    /// Give a boxed variable a new value: a new cell in its box (or the value written in place when nothing else holds
    /// the old one), so every holder of the box sees it and anything that took the old value keeps it.
    fn assign_boxed(held: &Arc<RwLock<ValRef<Val>>>, val: Val) {
        let mut cell = held.write();
        if Arc::strong_count(&cell.0) == 1 && Arc::weak_count(&cell.0) == 0 {
            *cell.write() = val;
        } else {
            let before = crate::model::shape::shape_of(&cell.0.read());
            crate::model::shape::value_changed(before, &val);
            *cell = ValRef::new(val);
        }
    }

    /// Try to set this variable.
    /// Will error if not able to set.
    pub fn set(&mut self, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        // the most common set (Ex. `i += 1`): a number, bool, string, or null, into a variable that holds its own value
        // of the same type (or no declared type): what set_value does, without its cases (nothing else can see it)
        if self.mutable {
            if let (Cell::Inline(held), Cell::Inline(new)) = (&mut self.cell, &var.cell) {
                if matches!(new, Val::Num(_) | Val::Bool(_) | Val::Str(_) | Val::Null) && self.vtype.as_ref().is_none_or(|vtype| **vtype == new.spec_type(graph)) {
                    *held = new.clone();
                    return Ok(());
                }
            }
        }
        // an object, function, or data assigned (or assigned over) can change what a name finds (see model::shape);
        // a write in place counts itself, this is for a variable given a new cell
        // (a value held only by this variable is a local's, which no name finds through)
        let inline = matches!(self.cell, Cell::Inline(_));
        let before = if inline { None } else { crate::model::shape::shape_of(&self.read()) };
        let res = self.set_value(var, graph, context);
        if !inline || !matches!(self.cell, Cell::Inline(_)) { crate::model::shape::value_changed(before, &self.read()); }
        res
    }

    fn set_value(&mut self, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        if self.mutable {
            if var.by_ref() {
                self.cell = var.cell.clone();
                if let Some(vtype) = &self.vtype {
                    if **vtype != var.spec_type(graph) {
                        let vtype = vtype.clone();
                        if let Err(error) = self.write().cast(&vtype, graph, context) {
                            return Err(error);
                        }
                    }
                } else {
                    self.vtype = var.vtype.clone();
                }
                self.note_obj_holder(graph);
                return Ok(());
            }

            if self.same_cell(var) {
                // already this variable's value (Ex. `list += [3]` changed it in place): nothing to set, beyond a cast
                // to this variable's type
                if let Some(vtype) = self.vtype.clone() {
                    let spec = var.spec_type(graph);
                    if *vtype != spec { self.write().cast(&vtype, graph, context)?; }
                }
                self.note_obj_holder(graph);
                return Ok(());
            }

            let mut val = var.get();
            if let Some(vtype) = &self.vtype {
                if **vtype != val.spec_type(graph) {
                    if let Err(error) = val.cast(vtype, graph, context) {
                        return Err(error);
                    }
                }
            }
            match &mut self.cell {
                // held only here: a value type stays here, a collection gets a cell of its own (it's shared when
                // loaded)
                Cell::Inline(held) => {
                    if val.val_type() { *held = val; } else { self.cell = Cell::Shared(ValRef::new(val)); }
                },
                Cell::Shared(cell) => {
                    if !cell.1 {
                        // assigning gives the variable its new value: anything else holding the old one (Ex.
                        // `const b = a` with a list) keeps it, as in most languages. When nothing else holds the old
                        // value, writing in place is the same and allocates nothing. A shared cell stays one (a
                        // field's value is always in one).
                        if Arc::strong_count(&cell.0) == 1 && Arc::weak_count(&cell.0) == 0 {
                            *cell.write() = val;
                        } else {
                            *cell = ValRef::new(val);
                        }
                    } else {
                        // a reference to a field's value: the field's value itself changes
                        if val.holds(&cell.0) { return Err(Error::Custom(HOLDS_ITSELF.into())); } // Ex. `l = [l]`
                        *cell.write() = val;
                    }
                },
                // shared with an arrow or a reference: every holder sees the new value
                Cell::Boxed(held, _) => Self::assign_boxed(held, val),
                // a reference to a collection's item: a new item in its place
                Cell::Slot(slot) => slot.assign(val).map_err(|error| Error::Custom(error.into()))?,
            }
            self.note_obj_holder(graph);
            Ok(())
        } else {
            Err(Error::AssignConst)
        }
    }

    /// Set a variable an arrow function captured, from inside the arrow (the captured variables can't change, only
    /// what's in their boxes): the variable it came from sees the new value too.
    pub fn set_shared(&self, var: &Variable, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        if !self.mutable { return Err(Error::AssignConst); }
        let mut val = var.get();
        if let Some(vtype) = &self.vtype {
            if **vtype != val.spec_type(graph) {
                val.cast(vtype, graph, context)?;
            }
        }
        match &self.cell {
            Cell::Boxed(held, _) => Self::assign_boxed(held, val),
            Cell::Slot(slot) => slot.assign(val).map_err(|error| Error::Custom(error.into()))?,
            Cell::Shared(cell) => {
                if val.holds(&cell.0) { return Err(Error::Custom(HOLDS_ITSELF.into())); }
                *cell.write() = val;
            },
            Cell::Inline(_) => {
                debug_assert!(false, "set_shared on a variable that isn't shared");
                return Err(Error::Custom("a captured variable isn't shared".into()));
            },
        }
        self.note_obj_holder(graph);
        Ok(())
    }

    /// This variable may be a field's (or share a field's value), so an object set here has a holder that isn't
    /// known: dropping that object searches the whole graph for fields that hold it.
    fn note_obj_holder(&self, graph: &mut Graph) {
        if let Some(obj) = self.try_obj() {
            graph.add_field_holder(&obj, None);
        }
    }

    /// This variable, ready for an op to change its value: as it is when nothing else holds its value, else with a
    /// copy of it.
    pub fn unshared(self) -> Self {
        // a value held only here (Ex. a temporary, or a copied number) can change in place; a list, map, set, or
        // tuple held by a variable too gets copied first, so `a + b` never changes `a` (structural sharing keeps
        // the copy cheap)
        let held_elsewhere = match &self.cell {
            Cell::Inline(_) => false,
            Cell::Shared(cell) => !cell.read().val_type() && Arc::strong_count(&cell.0) > 1,
            Cell::Boxed(held, _) => { let cell = held.read(); !cell.read().val_type() && Arc::strong_count(&cell.0) > 1 },
            // an item in a collection: an op never changes it in place
            Cell::Slot(_) => true,
        };
        if held_elsewhere { self.with_val(self.get()) } else { self }
    }

    /// Stack var from this var (LoadVariable).
    /// This is the variable that gets loaded onto the stack.
    /// Not always a direct clone because of value types: a value type is copied (into the stack variable itself)
    /// unless it's loaded or held by reference, and anything else shares this variable's cell. A reference needs a
    /// shared cell to give out, so a variable held by itself is loaded with `load`, which can make one.
    pub fn stack_var(&self, by_ref: bool) -> Self {
        // the copy's cell, made once (not a clone of this one that's then replaced)
        let cell = match &self.cell {
            Cell::Inline(val) => {
                debug_assert!(!by_ref, "a reference to a value that isn't in a shared cell (load it with Variable::load)");
                Cell::Inline(val.clone())
            },
            Cell::Shared(cell) => {
                if by_ref || cell.1 {
                    let mut shared = cell.clone();
                    shared.1 = true; // a reference (by_ref), or already one
                    Cell::Shared(shared)
                } else {
                    let held = cell.read();
                    if held.val_type() { Cell::Inline(held.clone()) } else { drop(held); Cell::Shared(cell.clone()) }
                }
            },
            Cell::Boxed(held, is_ref) => {
                if by_ref || *is_ref {
                    // a reference shares the box (and loading a reference gives the same reference, as before)
                    Cell::Boxed(held.clone(), true)
                } else {
                    // the value it holds now: a copy of a value type, else its cell (not the box)
                    let boxed = held.read();
                    let val = boxed.read();
                    if val.val_type() { Cell::Inline(val.clone()) } else { drop(val); Cell::Shared(ValRef(boxed.0.clone(), false)) }
                }
            },
            // loading a reference gives the same reference
            Cell::Slot(slot) => Cell::Slot(slot.clone()),
        };
        Self { cell, mutable: self.mutable, vtype: self.vtype.clone() }
    }

    /// Load this variable onto the stack (see `stack_var`): a reference (`&x`) shares the variable itself, putting
    /// it in a box first, so assigning through the reference changes it and assigning it changes what the reference
    /// sees.
    pub fn load(&mut self, by_ref: bool) -> Self {
        match &self.cell {
            Cell::Inline(val) => {
                if by_ref { self.box_up(); } else if !val.val_type() { self.share(); }
            },
            Cell::Shared(cell) => {
                if by_ref && !cell.1 { self.box_up(); }
            },
            Cell::Boxed(..) | Cell::Slot(_) => {},
        }
        self.stack_var(by_ref)
    }

    #[inline(always)]
    /// The number this variable holds itself (not in a shared cell), to change in place (Ex. `i += 1`).
    pub(crate) fn own_num_mut(&mut self) -> Option<&mut crate::runtime::Num> {
        match &mut self.cell {
            Cell::Inline(Val::Num(num)) => Some(num),
            _ => None,
        }
    }

    #[inline]
    /// Get a value from this variable.
    /// Vals are pretty cheap to clone.
    pub fn get(&self) -> Val {
        self.read().clone()
    }

    #[inline]
    /// Read this variable's value.
    pub fn read(&self) -> ValRead<'_> {
        match &self.cell {
            Cell::Inline(val) => ValRead::Inline(val),
            Cell::Shared(cell) => ValRead::Shared(cell.read()),
            Cell::Boxed(held, _) => ValRead::Boxed(held.read().0.read_arc()),
            Cell::Slot(slot) => Self::read_slot(slot),
        }
    }

    #[inline]
    /// Change this variable's value in place: whatever shares it (a reference, a collection that holds it) sees the
    /// change.
    pub fn write(&mut self) -> ValWrite<'_> {
        match &mut self.cell {
            Cell::Inline(val) => ValWrite::Inline(val),
            Cell::Shared(cell) => ValWrite::Shared(cell.write()),
            Cell::Boxed(held, _) => ValWrite::Boxed(Shaped::new(held.read().0.write_arc())),
            Cell::Slot(slot) => Self::write_slot(slot),
        }
    }

    #[cold]
    #[inline(never)]
    /// A reference to an item, read: a lock on a shared item's cell, or a copy of a plain value.
    fn read_slot(slot: &Slot) -> ValRead<'static> {
        match slot.item() {
            Some(Item::Shared(cell)) => ValRead::Boxed(cell.0.read_arc()),
            Some(Item::Inline(val)) => ValRead::Owned(val),
            None => ValRead::Owned(Val::Null), // the place is gone (Ex. the list got shorter)
        }
    }

    #[cold]
    #[inline(never)]
    /// A reference to an item, to change in place: the item's cell (a plain value moves into one), so the change is in
    /// the collection; a place that's gone changes nothing.
    fn write_slot(slot: &Slot) -> ValWrite<'static> {
        let cell = slot.share().unwrap_or_else(|| ValRef::new(Val::Null));
        ValWrite::Boxed(Shaped::new(cell.0.write_arc()))
    }

    /// This variable (its type, and whether it's mutable) holding `val`: held by itself if this variable's value is,
    /// else in a cell of its own.
    pub fn with_val(&self, val: Val) -> Self {
        let mut var = self.clone();
        var.cell = match &self.cell {
            Cell::Inline(_) => Cell::Inline(val),
            Cell::Shared(_) | Cell::Boxed(..) | Cell::Slot(_) => Cell::Shared(ValRef::new(val)),
        };
        var
    }

    /// This variable's value as an item of a collection (see Item), using up the variable: a plain value only this
    /// variable holds goes in place, anything else keeps its cell (a collection, a value others hold).
    pub fn into_item(self) -> Item {
        match self.cell {
            Cell::Inline(val) => Item::Inline(val),
            Cell::Shared(cell) => Item::from_cell(cell),
            Cell::Boxed(held, _) => Item::from_cell(held.read().clone()),
            Cell::Slot(slot) => slot.item().unwrap_or(Item::Inline(Val::Null)),
        }
    }

    /// This variable's value as an item, to look up or compare (Ex. a key in a map): a copy of a plain value, or the
    /// variable's cell.
    pub fn to_item(&self) -> Item {
        match &self.cell {
            Cell::Inline(val) => Item::Inline(val.clone()),
            Cell::Slot(slot) => slot.item().unwrap_or(Item::Inline(Val::Null)),
            _ => Item::from_cell(self.current_cell().expect("a cell")),
        }
    }

    #[inline]
    /// This variable's value as a cell to keep (Ex. an item in a list, a key in a map), using up the variable.
    pub fn into_cell(self) -> ValRef<Val> {
        match self.cell {
            Cell::Inline(val) => ValRef::new(val),
            Cell::Shared(cell) => cell,
            Cell::Boxed(held, _) => held.read().clone(),
            Cell::Slot(slot) => slot.share().unwrap_or_else(|| ValRef::new(Val::Null)),
        }
    }

    #[inline]
    /// Another handle to this variable's cell: a change through either is seen by both. A value held by this
    /// variable itself has no cell to share, so it's a new cell with a copy (use `share` first to share it).
    pub fn cell(&self) -> ValRef<Val> {
        match &self.cell {
            Cell::Inline(val) => ValRef::new(val.clone()),
            Cell::Slot(slot) => slot.share().unwrap_or_else(|| ValRef::new(Val::Null)),
            _ => self.current_cell().expect("a cell"),
        }
    }

    #[inline]
    /// A cell for this variable's value, as loading it does: a copy of a value type (unless by reference), else
    /// this variable's cell.
    pub fn duplicate_cell(&self, by_ref: bool) -> ValRef<Val> {
        match &self.cell {
            Cell::Inline(val) => {
                debug_assert!(!by_ref, "a reference to a value that isn't in a shared cell");
                ValRef::new(val.clone())
            },
            Cell::Shared(cell) => cell.duplicate(by_ref),
            Cell::Boxed(held, is_ref) => held.read().duplicate(by_ref || *is_ref),
            Cell::Slot(slot) => slot.share().unwrap_or_else(|| ValRef::new(Val::Null)).duplicate(true),
        }
    }

    #[inline]
    /// Do this variable and `other` share one cell (so a change to either is a change to both)?
    pub fn same_cell(&self, other: &Self) -> bool {
        match (&self.cell, &other.cell) {
            (Cell::Inline(_), _) | (_, Cell::Inline(_)) => false,
            (Cell::Shared(a), Cell::Shared(b)) => Arc::ptr_eq(&a.0, &b.0),
            // two references to one place in one collection (Ex. `swap(&l[i], &l[j])` with i == j)
            (Cell::Slot(a), Cell::Slot(b)) => a.same_place(b) || match (self.current_cell(), other.current_cell()) {
                (Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0),
                _ => false,
            },
            _ => match (self.current_cell(), other.current_cell()) {
                (Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0),
                _ => false,
            },
        }
    }

    #[inline]
    /// Would putting `item` in this variable's value make the value hold itself? A value held by the variable
    /// itself can't be in anything else.
    pub fn would_hold(&self, item: &Item) -> bool {
        match self.current_cell() {
            Some(cell) => item.would_hold(&cell),
            None => false,
        }
    }

    #[inline]
    /// Would putting `other`'s value in this variable's value make the value hold itself?
    pub fn would_hold_var(&self, other: &Self) -> bool {
        let Some(cell) = self.current_cell() else { return false; };
        match other.current_cell() {
            Some(item) => cell.would_hold_itself(&item),
            None => other.read().holds(&cell.0),
        }
    }

    #[inline]
    /// Try extracting an object reference from this var.
    pub fn try_obj(&self) -> Option<NodeRef> {
        self.read().try_obj()
    }

    #[inline]
    /// Try extracting a data reference from this var.
    pub fn try_data_or_func(&self) -> Option<DataRef> {
        self.read().try_data_or_func()
    }

    #[inline]
    /// Try extracting a function value from this var (with what an arrow captured).
    pub fn try_func(&self) -> Option<FnRef> {
        self.read().try_func()
    }

    #[inline]
    /// Try extracting a promise from this var.
    pub fn try_promise(&self) -> Option<(SId, Type)> {
        self.read().try_promise()
    }

    #[inline]
    /// Is this var a value type?
    pub fn value_type(&self) -> bool {
        self.read().val_type()
    }

    #[inline]
    /// Cast this variable to a new type.
    pub fn cast(&mut self, target: &Type, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        // already that type (most casts: an argument, a declared variable): nothing to change, so no write lock
        if self.is_type_of(target, graph) { return Ok(()); }
        self.write().cast(target, graph, context)
    }

    #[inline]
    /// Would a cast to this type leave this variable as it is (it's already of the type)? Never for an object (its
    /// cast can do more than check its type, so it always runs).
    pub fn is_type_of(&self, target: &Type, graph: &Graph) -> bool {
        let val = self.read();
        !val.obj() && val.is_type(target, graph)
    }

    #[inline]
    /// Is this variable truthy?
    pub fn truthy(&self) -> bool {
        self.read().truthy()
    }

    #[inline]
    /// Is this variable null?
    pub fn null(&self) -> bool {
        self.read().null()
    }

    #[inline]
    /// Is this variable a dangling object reference?
    pub fn dangling_obj(&self, graph: &Graph) -> bool {
        if let Some(obj) = self.try_obj() {
            !obj.node_exists(graph)
        } else {
            false
        }
    }

    #[inline]
    /// Is this variable a data reference?
    pub fn is_data_ref(&self, data: &DataRef) -> bool {
        self.read().is_data_ref(data)
    }

    #[inline]
    /// Variables generic type.
    pub fn gen_type(&self) -> Type {
        self.read().gen_type()
    }

    #[inline]
    /// Specific type.
    pub fn spec_type(&self, graph: &Graph) -> Type {
        self.read().spec_type(graph)
    }

    #[inline]
    /// Instance of another variable?
    pub fn instance_of(&self, other: &Self, graph: &Graph) -> Result<bool, Error> {
        if let Some(oref) = other.try_obj() {
            return self.read().instance_of(&oref, graph);
        }
        Ok(false)
    }

    #[inline]
    /// Get this values library name.
    pub fn lib_name(&self, graph: &Graph) -> ArcStr {
        self.read().lib_name(graph)
    }

    #[inline]
    /// Drop this variable (data held within).
    pub fn drop_data(self, graph: &mut Graph) {
        self.read().drop_data(graph);
    }
    

    /*****************************************************************************
     * Ops.
     *****************************************************************************/
    
    /// Greater than?
    pub fn gt(&self, rhs: &Self, graph: &Graph) -> Result<Self, Error> {
        self.gt_val(rhs.read().deref(), graph)
    }

    /// The same, with the right value as a value.
    pub fn gt_val(&self, rhs: &Val, graph: &Graph) -> Result<Self, Error> {
        self.read().gt(rhs, graph).map(Self::val)
    }

    /// Less than?
    pub fn lt(&self, rhs: &Self, graph: &Graph) -> Result<Self, Error> {
        self.lt_val(rhs.read().deref(), graph)
    }

    /// The same, with the right value as a value.
    pub fn lt_val(&self, rhs: &Val, graph: &Graph) -> Result<Self, Error> {
        self.read().lt(rhs, graph).map(Self::val)
    }

    /// Greater than or equal?
    pub fn gte(&self, rhs: &Self, graph: &Graph) -> Result<Self, Error> {
        self.gte_val(rhs.read().deref(), graph)
    }

    /// The same, with the right value as a value.
    pub fn gte_val(&self, rhs: &Val, graph: &Graph) -> Result<Self, Error> {
        self.read().gte(rhs, graph).map(Self::val)
    }

    /// Less than or equal?
    pub fn lte(&self, rhs: &Self, graph: &Graph) -> Result<Self, Error> {
        self.lte_val(rhs.read().deref(), graph)
    }

    /// The same, with the right value as a value.
    pub fn lte_val(&self, rhs: &Val, graph: &Graph) -> Result<Self, Error> {
        self.read().lte(rhs, graph).map(Self::val)
    }

    /// Equal?
    pub fn equal(&self, rhs: &Self) -> Result<Self, Error> {
        self.equal_val(rhs.read().deref())
    }

    /// The same, with the right value as a value.
    pub fn equal_val(&self, rhs: &Val) -> Result<Self, Error> {
        self.read().equal(rhs).map(Self::val)
    }

    /// Not equal?
    pub fn not_equal(&self, rhs: &Self) -> Result<Self, Error> {
        self.not_equal_val(rhs.read().deref())
    }

    /// The same, with the right value as a value.
    pub fn not_equal_val(&self, rhs: &Val) -> Result<Self, Error> {
        self.read().not_equal(rhs).map(Self::val)
    }

    /// Copy.
    pub fn deep_copy(&self, graph: &mut Graph, context: Option<NodeRef>) -> Self {
        let copy = self.read().deep_copy(graph, context);
        self.with_val(copy)
    }

    #[inline]
    /// Add.
    pub fn add(&mut self, rhs: Self, graph: &mut Graph) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.add_val(rhs, graph)
    }

    #[inline]
    /// The same, with the right value as a value (Ex. a literal, which needs no variable).
    pub fn add_val(&mut self, rhs: Val, graph: &mut Graph) -> Result<(), Error> {
        let mut lhs = self.write();
        if lhs.empty() || rhs.empty() { return Err(null_arithmetic(lhs.empty(), rhs.empty(), "add")); }
        lhs.add(rhs, graph)
    }

    #[inline]
    /// Subtract.
    pub fn sub(&mut self, rhs: Self, graph: &mut Graph) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.sub_val(rhs, graph)
    }

    #[inline]
    /// The same, with the right value as a value (Ex. a literal, which needs no variable).
    pub fn sub_val(&mut self, rhs: Val, graph: &mut Graph) -> Result<(), Error> {
        let mut lhs = self.write();
        if lhs.empty() || rhs.empty() { return Err(null_arithmetic(lhs.empty(), rhs.empty(), "subtract")); }
        lhs.sub(rhs, graph)
    }

    #[inline]
    /// Multiply.
    pub fn mul(&mut self, rhs: Self, graph: &mut Graph) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.mul_val(rhs, graph)
    }

    #[inline]
    /// The same, with the right value as a value (Ex. a literal, which needs no variable).
    pub fn mul_val(&mut self, rhs: Val, graph: &mut Graph) -> Result<(), Error> {
        let mut lhs = self.write();
        if lhs.empty() || rhs.empty() { return Err(null_arithmetic(lhs.empty(), rhs.empty(), "multiply")); }
        lhs.mul(rhs, graph)
    }

    #[inline]
    /// Divide.
    pub fn div(&mut self, rhs: Self, graph: &mut Graph) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.div_val(rhs, graph)
    }

    #[inline]
    /// The same, with the right value as a value (Ex. a literal, which needs no variable).
    pub fn div_val(&mut self, rhs: Val, graph: &mut Graph) -> Result<(), Error> {
        let mut lhs = self.write();
        if lhs.empty() || rhs.empty() { return Err(null_arithmetic(lhs.empty(), rhs.empty(), "divide")); }
        lhs.div(rhs, graph)
    }

    #[inline]
    /// Mod.
    pub fn rem(&mut self, rhs: Self, graph: &mut Graph) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.rem_val(rhs, graph)
    }

    #[inline]
    /// The same, with the right value as a value (Ex. a literal, which needs no variable).
    pub fn rem_val(&mut self, rhs: Val, graph: &mut Graph) -> Result<(), Error> {
        let mut lhs = self.write();
        if lhs.empty() || rhs.empty() { return Err(null_arithmetic(lhs.empty(), rhs.empty(), "take the remainder of")); }
        lhs.rem(rhs, graph)
    }

    #[inline]
    /// Bit And.
    pub fn bit_and(&mut self, rhs: Self) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.bit_and_val(rhs)
    }

    #[inline]
    /// The same, with the right value as a value.
    pub fn bit_and_val(&mut self, rhs: Val) -> Result<(), Error> {
        self.write().bit_and(rhs)?;
        Ok(())
    }

    #[inline]
    /// Bit Or.
    pub fn bit_or(&mut self, rhs: Self) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.bit_or_val(rhs)
    }

    #[inline]
    /// The same, with the right value as a value.
    pub fn bit_or_val(&mut self, rhs: Val) -> Result<(), Error> {
        self.write().bit_or(rhs)?;
        Ok(())
    }

    #[inline]
    /// Bit XOr.
    pub fn bit_xor(&mut self, rhs: Self) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.bit_xor_val(rhs)
    }

    #[inline]
    /// The same, with the right value as a value.
    pub fn bit_xor_val(&mut self, rhs: Val) -> Result<(), Error> {
        self.write().bit_xor(rhs)?;
        Ok(())
    }

    #[inline]
    /// Bit Shift Left.
    pub fn bit_shl(&mut self, rhs: Self) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.bit_shl_val(rhs)
    }

    #[inline]
    /// The same, with the right value as a value.
    pub fn bit_shl_val(&mut self, rhs: Val) -> Result<(), Error> {
        self.write().bit_shl(rhs)?;
        Ok(())
    }

    #[inline]
    /// Bit Shift Right.
    pub fn bit_shr(&mut self, rhs: Self) -> Result<(), Error> {
        let rhs = rhs.read().clone();
        self.bit_shr_val(rhs)
    }

    #[inline]
    /// The same, with the right value as a value.
    pub fn bit_shr_val(&mut self, rhs: Val) -> Result<(), Error> {
        self.write().bit_shr(rhs)?;
        Ok(())
    }
}


#[cold]
/// Arithmetic with a null operand is an error (use ?? to give a default).
fn null_arithmetic(left: bool, right: bool, op: &str) -> Error {
    let side = if left && right { "both values are" } else if left { "the left value is" } else { "the right value is" };
    Error::NullArithmetic(format!("cannot {op} null: {side} null or missing (use ?? to give a default)"))
}
