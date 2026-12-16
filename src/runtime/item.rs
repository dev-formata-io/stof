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

use std::{cmp::Ordering, hash::{Hash, Hasher}, ops::{Deref, DerefMut}, sync::Arc};
use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use serde::{Deserialize, Serialize};
use crate::runtime::{Val, ValRef};


/// An item of a list, tuple, map, or set.
///
/// A plain value (a number, string, bool, version, or object or function reference) is kept in the collection itself,
/// so a collection of them allocates nothing per item. A collection inside a collection gets a shared cell, so it's
/// shared when it's taken out (`outer[0].push_back(x)` changes the list in `outer`), as a collection a variable holds
/// is. A reference to an item (`&list[0]`) refers to its place in the collection (see Variable), not to the item.
#[derive(Debug, Clone)]
pub enum Item {
    Inline(Val),
    Shared(ValRef<Val>),
}
impl Item {
    /// An item holding `val`: in place if it's a plain value, else in a shared cell.
    pub fn new(val: Val) -> Self {
        if val.val_type() { Self::Inline(val) } else { Self::Shared(ValRef::new(val)) }
    }

    /// An item for a value already in a cell (Ex. a variable's): a plain value that only that cell holds, and not by
    /// reference, goes in place; anything else keeps the cell (a collection, or a value others hold).
    pub fn from_cell(cell: ValRef<Val>) -> Self {
        if !cell.1 && Arc::strong_count(&cell.0) == 1 && cell.0.read().val_type() {
            match Arc::try_unwrap(cell.0) {
                Ok(lock) => return Self::Inline(lock.into_inner()),
                Err(arc) => return Self::Shared(ValRef(arc, false)),
            }
        }
        Self::Shared(cell)
    }

    #[inline]
    /// Read this item's value.
    pub fn read(&self) -> ItemRead<'_> {
        match self {
            Self::Inline(val) => ItemRead::Inline(val),
            Self::Shared(cell) => ItemRead::Shared(cell.read()),
        }
    }

    #[inline]
    /// Change this item's value in place (a shared item's change is seen wherever it's held).
    pub fn write(&mut self) -> ItemWrite<'_> {
        match self {
            Self::Inline(val) => ItemWrite::Inline(val),
            Self::Shared(cell) => ItemWrite::Shared(cell.write()),
        }
    }

    #[inline]
    /// A copy of this item's value.
    pub fn get(&self) -> Val {
        self.read().clone()
    }

    #[inline]
    /// This item's shared cell, if it has one.
    pub fn cell(&self) -> Option<&ValRef<Val>> {
        match self {
            Self::Shared(cell) => Some(cell),
            Self::Inline(_) => None,
        }
    }

    /// This item's shared cell, moving a plain value into one first (Ex. for a reference to the item's value that a
    /// change in place goes through).
    pub fn share(&mut self) -> ValRef<Val> {
        if let Self::Inline(val) = self {
            let val = std::mem::take(val);
            *self = Self::Shared(ValRef::new(val));
        }
        match self {
            Self::Shared(cell) => cell.clone(),
            Self::Inline(_) => unreachable!(),
        }
    }

    /// This item as a cell to load (Ex. as a variable's value): a shared item's cell (by reference if asked), or a
    /// new cell with a copy of a plain value.
    pub fn duplicate(&self, by_ref: bool) -> ValRef<Val> {
        match self {
            Self::Inline(val) => {
                let mut cell = ValRef::new(val.clone());
                cell.1 = by_ref;
                cell
            },
            Self::Shared(cell) => cell.duplicate(by_ref),
        }
    }

    /// Is this item that very cell (not just an equal value)?
    pub fn is_cell(&self, target: &Arc<RwLock<Val>>) -> bool {
        matches!(self, Self::Shared(cell) if Arc::ptr_eq(&cell.0, target))
    }

    /// Would putting this item in the value in `target` make that value hold itself (see Val::holds)?
    pub fn would_hold(&self, target: &ValRef<Val>) -> bool {
        match self {
            Self::Shared(cell) => target.would_hold_itself(cell),
            Self::Inline(val) => val.holds(&target.0),
        }
    }
}
impl From<Val> for Item {
    fn from(val: Val) -> Self {
        Self::new(val)
    }
}
impl From<ValRef<Val>> for Item {
    fn from(cell: ValRef<Val>) -> Self {
        Self::from_cell(cell)
    }
}
impl Serialize for Item {
    /// Written as an item was when every item had a cell (the value, and whether it's by reference), so documents
    /// compiled before load the same.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTupleStruct;
        match self {
            Self::Shared(cell) => cell.serialize(serializer),
            Self::Inline(val) => {
                let mut state = serializer.serialize_tuple_struct("ValRef", 2)?;
                state.serialize_field(val)?;
                state.serialize_field(&false)?;
                state.end()
            },
        }
    }
}
impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_cell(ValRef::deserialize(deserializer)?))
    }
}
impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        *self.read() == *other.read()
    }
}
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Item {
    fn cmp(&self, other: &Self) -> Ordering {
        self.read().cmp(&other.read())
    }
}
impl Hash for Item {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.read().hash(state);
    }
}


/// An item's value, read: the value itself, or a read lock on its shared cell.
pub enum ItemRead<'a> {
    Inline(&'a Val),
    Shared(RwLockReadGuard<'a, Val>),
}
impl Deref for ItemRead<'_> {
    type Target = Val;
    #[inline(always)]
    fn deref(&self) -> &Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
        }
    }
}

/// An item's value, to change in place: the value itself, or a write lock on its shared cell.
pub enum ItemWrite<'a> {
    Inline(&'a mut Val),
    Shared(crate::model::shape::Shaped<RwLockWriteGuard<'a, Val>>),
}
impl Deref for ItemWrite<'_> {
    type Target = Val;
    #[inline(always)]
    fn deref(&self) -> &Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
        }
    }
}
impl DerefMut for ItemWrite<'_> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Val {
        match self {
            Self::Inline(val) => val,
            Self::Shared(guard) => guard,
        }
    }
}


/// Where an item is in its collection: its index in a list or tuple, or its key in a map.
#[derive(Debug, Clone)]
pub enum SlotKey {
    Index(usize),
    Key(Item),
}

#[derive(Debug, Clone)]
/// A place in a collection: what a reference to an item (`&list[i]`, `&map[k]`) refers to. Reading it reads the item
/// there now, assigning it puts a new item there, and assigning the item (`list[i] = v`) changes what the reference
/// sees, as a reference to a variable or field does.
pub struct Slot {
    pub collection: ValRef<Val>,
    pub key: SlotKey,
}
impl Slot {
    /// Is this the same place as `other` (the same collection, and the same index or key)?
    pub fn same_place(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.collection.0, &other.collection.0) && match (&self.key, &other.key) {
            (SlotKey::Index(a), SlotKey::Index(b)) => a == b,
            (SlotKey::Key(a), SlotKey::Key(b)) => a == b,
            _ => false,
        }
    }

    /// The item in this place now (none when it's gone: past the end of the list, or a key the map doesn't have).
    pub fn item(&self) -> Option<Item> {
        // the collection is only ever locked for the length of one operation on it, on this thread: when it's busy,
        // that operation is reading this reference, and waiting would never end (operations take their arguments
        // before locking the collection they change, so this is a bug when it happens)
        let Some(collection) = self.collection.0.try_read_recursive() else {
            debug_assert!(false, "a reference to an item, read while its collection is locked");
            return None;
        };
        match (&*collection, &self.key) {
            (Val::List(items) | Val::Tup(items), SlotKey::Index(index)) => items.get(*index).cloned(),
            (Val::Map(map), SlotKey::Key(key)) => map.get(key).cloned(),
            _ => None,
        }
    }

    /// The item's shared cell, moving a plain value into one first, so a change in place reaches the collection.
    pub fn share(&self) -> Option<ValRef<Val>> {
        if let Some(Item::Shared(cell)) = self.item() { return Some(cell); }
        let Some(mut collection) = self.collection.0.try_write() else {
            debug_assert!(false, "a reference to an item, changed while its collection is locked");
            return None;
        };
        match (&mut *collection, &self.key) {
            (Val::List(items) | Val::Tup(items), SlotKey::Index(index)) => items.get_mut(*index).map(|item| item.share()),
            (Val::Map(map), SlotKey::Key(key)) => map.get_mut(key).map(|item| item.share()),
            _ => None,
        }
    }

    /// Put a new item in this place: a list's or tuple's index must be in it, a map gets the key if it didn't have it.
    pub fn assign(&self, val: Val) -> Result<(), String> {
        if val.holds(&self.collection.0) {
            return Err(crate::runtime::value::HOLDS_ITSELF.into());
        }
        let Some(mut collection) = self.collection.0.try_write() else {
            debug_assert!(false, "a reference to an item, assigned while its collection is locked");
            return Err("a reference to an item can't be assigned while its collection is changing".into());
        };
        let place = match (&mut *collection, &self.key) {
            (Val::List(items) | Val::Tup(items), SlotKey::Index(index)) => {
                let len = items.len();
                match items.get_mut(*index) {
                    Some(place) => place,
                    None => return Err(format!("index {index} isn't in this collection (length {len})")),
                }
            },
            (Val::Map(map), SlotKey::Key(key)) => {
                if !map.contains_key(key) {
                    map.insert(key.clone(), Item::new(val));
                    return Ok(());
                }
                map.get_mut(key).expect("a key the map has")
            },
            _ => return Err("the collection this reference is in changed type".into()),
        };
        if let Item::Shared(cell) = place {
            if cell.1 {
                // the item is itself a reference (Ex. a field's value in a tuple `obj.at(i)` made): what it refers to
                // changes, as assigning through any reference does
                if val.holds(&cell.0) { return Err(crate::runtime::value::HOLDS_ITSELF.into()); }
                *cell.write() = val;
                return Ok(());
            }
        }
        *place = Item::new(val);
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use crate::{model::{Graph, Profile}, runtime::{Item, Runtime, Val}};

    fn call(src: &str, func: &str) -> Val {
        let mut graph = Graph::default();
        graph.parse_stof_src(src, None, Profile::prod()).unwrap();
        Runtime::call(&mut graph, func, vec![]).unwrap()
    }

    fn all_inline<'a>(items: impl Iterator<Item = &'a Item>) -> bool {
        let mut count = 0;
        for item in items {
            if item.cell().is_some() { return false; }
            count += 1;
        }
        count > 0
    }

    #[test]
    /// An item is no bigger than a value: a plain value in place, or a shared cell.
    fn item_stays_small() {
        assert!(std::mem::size_of::<Item>() <= 40, "Item is {} bytes", std::mem::size_of::<Item>());
    }

    #[test]
    /// Plain values are kept in their collection (no cell, so nothing allocated per item), however the collection was
    /// made or changed; a collection inside one gets a cell, so it's shared when it's taken out.
    fn plain_items_are_in_place() {
        let src = r#"
            fn list() -> list { const l = [1, 'a', true]; l.push_back(2); l.insert(0, 3.5); l[1] = 9; l }
            fn tup() -> (int, str) { (1, 'a') }
            fn map() -> map { const m = {'a': 1}; m.insert('b', 2); m['c'] = 3; m }
            fn set() -> set { const s = {1, 2}; s.insert(3); s }
            fn nested() -> list { [[1], {'a': 1}] }
        "#;
        let Val::List(list) = call(src, "list") else { panic!("not a list") };
        assert!(all_inline(list.iter()));
        let Val::Tup(tup) = call(src, "tup") else { panic!("not a tuple") };
        assert!(all_inline(tup.iter()));
        let Val::Map(map) = call(src, "map") else { panic!("not a map") };
        assert!(all_inline(map.keys()) && all_inline(map.values()));
        let Val::Set(set) = call(src, "set") else { panic!("not a set") };
        assert!(all_inline(set.iter()));
        let Val::List(nested) = call(src, "nested") else { panic!("not a list") };
        assert!(nested.iter().all(|item| item.cell().is_some()));
    }

    #[test]
    /// A reference to an item refers to its place, so taking one and assigning through it (or swapping items) leaves
    /// plain items in place too.
    fn references_leave_items_in_place() {
        let src = r#"
            fn assigned() -> list { const l = [1, 2]; let r = &l[0]; r = 5; assert_eq(r, 5); l }
            fn swapped() -> list { const l = [1, 2]; swap(&l[0], &l[1]); assert_eq(l, [2, 1]); l }
            fn looped() -> list { const l = [1, 2]; for (let x in &l) { x += 1; } assert_eq(l, [2, 3]); l }
            fn mapped() -> map { const m = {'a': 1}; let r = &m['a']; r = 2; assert_eq(m, {'a': 2}); m }
        "#;
        for func in ["assigned", "swapped", "looped"] {
            let Val::List(list) = call(src, func) else { panic!("not a list") };
            assert!(all_inline(list.iter()), "{func}");
        }
        let Val::Map(map) = call(src, "mapped") else { panic!("not a map") };
        assert!(all_inline(map.values()));
    }
}
