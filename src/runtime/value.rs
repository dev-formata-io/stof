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

use core::str;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use std::{cmp::Ordering, hash::{Hash, Hasher}, ops::{Deref, DerefMut}, sync::Arc};
use arcstr::{literal, ArcStr};
use bytes::Bytes;
use imbl::{vector, OrdMap, OrdSet, Vector};
use serde::{Deserialize, Serialize};
use crate::{model::{export::json_value_from_node, Data, DataRef, Field, Func, Graph, FieldHolders, Node, NodeRef, PROTOTYPE_DATA_NAME, Prototype, SId}, parser::number::number, runtime::{semver, Error, Item, Num, NumT, Prompt, Type, Units, Variable, DATA, OBJ}};

thread_local! {
    /// While an object is deep copied: how deep the copy is, and each object copied with its copy, the outermost first.
    static COPIES: std::cell::RefCell<(usize, Vec<(NodeRef, NodeRef)>)> = const { std::cell::RefCell::new((0, Vec::new())) };
}

/// Start a deep copy (see `end_copy`).
fn begin_copy() {
    COPIES.with(|copies| copies.borrow_mut().0 += 1);
}

/// End a deep copy: when it's the outermost, the copies of sealed objects are sealed the same way (see
/// `Graph::carry_seals`). Every `begin_copy` has its `end_copy`, on errors too.
fn end_copy(graph: &mut Graph) {
    let copied = COPIES.with(|copies| {
        let mut copies = copies.borrow_mut();
        copies.0 -= 1;
        if copies.0 == 0 { std::mem::take(&mut copies.1) } else { Vec::new() }
    });
    if !copied.is_empty() { graph.carry_seals(&copied); }
}


/// The variables an arrow function captured where it was evaluated.
pub type Captured = Arc<FxHashMap<String, Variable>>;


#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
/// A function value: the function, and for an arrow, the variables it captured where it was evaluated. Each
/// evaluation is its own value with its own captures (Ex. arrows made in a loop each keep their iteration's
/// variables), and they go wherever the value goes. Stored, exported, compared, and hashed as the function's ID
/// alone: captures are runtime only, so BSTF and seal digests are the same as a plain function reference.
pub struct FnRef {
    pub dref: DataRef,
    #[serde(skip)]
    pub captured: Option<Captured>,
}
impl FnRef {
    /// A function value with what an arrow captured.
    pub fn new(dref: DataRef, captured: Option<Captured>) -> Self {
        Self { dref, captured }
    }
}
impl From<DataRef> for FnRef {
    fn from(dref: DataRef) -> Self {
        Self { dref, captured: None }
    }
}
impl Deref for FnRef {
    type Target = DataRef;
    fn deref(&self) -> &Self::Target {
        &self.dref
    }
}
impl PartialEq for FnRef {
    fn eq(&self, other: &Self) -> bool {
        self.dref == other.dref
    }
}
impl Eq for FnRef {}
impl PartialOrd for FnRef {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for FnRef {
    fn cmp(&self, other: &Self) -> Ordering {
        self.dref.cmp(&other.dref)
    }
}
impl Hash for FnRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.dref.hash(state);
    }
}
impl std::fmt::Debug for FnRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dref.fmt(f)
    }
}
impl std::fmt::Display for FnRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.dref.fmt(f)
    }
}


/// Value reference (value, by reference?).
#[derive(Serialize, Deserialize, Debug)]
pub struct ValRef<T: ?Sized>(pub Arc<RwLock<T>>, pub bool);
impl<T: ?Sized + Hash> Hash for ValRef<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.read().hash(state);
    }
}
impl<T: ?Sized> Deref for ValRef<T> {
    type Target = Arc<RwLock<T>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T: ?Sized> DerefMut for ValRef<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl ValRef<Val> {
    #[inline(always)]
    /// Lock this value to change it in place. Letting go of the lock counts a change to what names find when the value
    /// was or becomes an object, a function, or data (see `model::shape`). This shadows the lock's own `write`.
    pub fn write(&self) -> crate::model::shape::Shaped<parking_lot::RwLockWriteGuard<'_, Val>> {
        crate::model::shape::Shaped::new(self.0.write())
    }

    /// Create a new ValRef from a value.
    pub fn new(val: Val) -> Self {
        Self(Arc::new(RwLock::new(val)), false)
    }

    /// Duplicate this value, taking into account the reference setting & value type.
    /// If by_ref is set to true, then the value is forced to duplicate by reference.
    pub fn duplicate(&self, by_ref: bool) -> Self {
        let value_type = self.0.read().val_type();
        if value_type && !self.1 && !by_ref { // by value instead of by reference
            Self(Arc::new(RwLock::new(self.0.read().clone())), self.1)
        } else {
            let mut clone = self.clone();
            if by_ref { clone.1 = true; }
            clone
        }
    }
}

impl ValRef<Val> {
    /// Would putting `value` in this list, tuple, map, or set (or writing it in place of this value) make this value
    /// hold itself? See Val::holds.
    pub fn would_hold_itself(&self, value: &ValRef<Val>) -> bool {
        Arc::ptr_eq(&self.0, &value.0) || value.0.read().holds(&self.0)
    }
}

/// The error for a change that would make a value hold itself (see Val::holds).
pub const HOLDS_ITSELF: &str = "a list, tuple, map, or set can't hold itself";

impl PartialEq for ValRef<Val> {
    fn eq(&self, other: &Self) -> bool {
        self.0.read().eq(&other.0.read())
    }
}
impl Eq for ValRef<Val> {}
impl PartialOrd for ValRef<Val> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.0.read().partial_cmp(&other.0.read())
    }
}
impl Ord for ValRef<Val> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.read().cmp(&other.0.read())
    }
}
impl Clone for ValRef<Val> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), self.1)
    }
}


impl Val {
    /// Does this value hold `target` (that very value, not one equal to it), in a list, tuple, map, or set in it?
    /// Nothing may: a value that held itself would never finish printing, comparing, copying, or exporting. Never reads
    /// `target` itself, so it's safe to call while `target` is locked for writing. Deeper than any real data (4096
    /// levels) counts as holding it.
    pub fn holds(&self, target: &Arc<RwLock<Val>>) -> bool {
        fn walk(val: &Val, target: &Arc<RwLock<Val>>, depth: usize) -> bool {
            if depth > 4096 { return true; }
            let item = |item: &Item| item.is_cell(target) || walk(&item.read(), target, depth + 1);
            match val {
                Val::List(items) | Val::Tup(items) => items.iter().any(item),
                Val::Map(map) => map.iter().any(|(key, value)| item(key) || item(value)),
                Val::Set(set) => set.iter().any(item),
                _ => false,
            }
        }
        walk(self, target, 0)
    }
}


/// A version's parts: major, minor, patch, pre-release, and build.
pub type SemVer = (i32, i32, i32, Option<ArcStr>, Option<ArcStr>);


#[derive(Debug, Clone, Serialize, Deserialize, Default, Hash)]
/// Value.
pub enum Val {
    #[default]
    Void,
    Null,

    // A reference to another process (pid), and the type it resolves to (boxed: a type is large, and a promise rare)
    Promise(SId, Box<Type>),
    
    // Scalar types
    Bool(bool),
    Num(Num),
    Str(ArcStr),
    Blob(Bytes),
    Prompt(Box<Prompt>), // boxed: a prompt is large, and rare next to the values code moves around

    // Semantic Versioning as a value
    Ver(Box<SemVer>), // boxed: major, minor, patch, pre-release, and build; written as the five fields

    // Reference types
    Obj(NodeRef),
    Fn(FnRef),
    Data(DataRef),

    // Compound types
    List(Box<Vector<Item>>), // boxed: a vector is the largest payload, and every value would be its size
    Tup(Box<Vector<Item>>),
    Map(OrdMap<Item, Item>),
    Set(OrdSet<Item>),
}

impl From<&char> for Val {
    fn from(value: &char) -> Self {
        Self::Str(value.to_string().into())
    }
}
impl From<&str> for Val {
    fn from(value: &str) -> Self {
        Self::Str(value.into())
    }
}
impl From<&SId> for Val {
    fn from(value: &SId) -> Self {
        Self::Str(value.as_ref().into())
    }
}
impl From<u8> for Val {
    fn from(value: u8) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<u16> for Val {
    fn from(value: u16) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<u32> for Val {
    fn from(value: u32) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<u64> for Val {
    fn from(value: u64) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<u128> for Val {
    fn from(value: u128) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<i8> for Val {
    fn from(value: i8) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<i16> for Val {
    fn from(value: i16) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<i32> for Val {
    fn from(value: i32) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<i64> for Val {
    fn from(value: i64) -> Self {
        Self::Num(Num::Int(value))
    }
}
impl From<i128> for Val {
    fn from(value: i128) -> Self {
        Self::Num(Num::Int(value as i64))
    }
}
impl From<f32> for Val {
    fn from(value: f32) -> Self {
        Self::Num(Num::Float(value as f64))
    }
}
impl From<f64> for Val {
    fn from(value: f64) -> Self {
        Self::Num(Num::Float(value))
    }
}
impl From<bool> for Val {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<Vec<u8>> for Val {
    fn from(value: Vec<u8>) -> Self {
        Self::Blob(value.into())
    }
}
impl From<&[u8]> for Val {
    fn from(value: &[u8]) -> Self {
        Self::Blob(Bytes::copy_from_slice(value))
    }
}
impl From<Bytes> for Val {
    fn from(value: Bytes) -> Self {
        Self::Blob(value)
    }
}
impl<T: Into<Val>> From<(T, Units)> for Val {
    fn from(value: (T, Units)) -> Self {
        let mut val: Val = value.0.into();
        match &mut val {
            Val::Num(num) => {
                *num = num.cast(NumT::Units(value.1));
            },
            _ => {}
        }
        val
    }
}

impl PartialOrd for Val {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Val {
    /// Total order (sorting, sets and maps): must be consistent, so a value always equals itself.
    fn cmp(&self, other: &Self) -> Ordering {
        match self {
            Self::Void => if let Self::Void = other { Ordering::Equal } else { Ordering::Less },
            Self::Null => if let Self::Null = other { Ordering::Equal } else { Ordering::Greater },
            Self::Bool(v) => {
                match other {
                    Self::Bool(ov) => v.cmp(ov),
                    Self::Void => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Num(v) => {
                match other {
                    Self::Num(ov) => v.total_cmp(ov),
                    Self::Bool(_) |
                    Self::Void => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(oval) => val.cmp(oval),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Prompt(prompt) => {
                match other {
                    Self::Prompt(oval) => prompt.text.cmp(&oval.text),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Obj(nref) => {
                match other {
                    Self::Obj(oref) => nref.cmp(oref),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Prompt(_) |
                    Self::Str(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Fn(dref) => {
                match other {
                    Self::Fn(oref) => dref.cmp(oref),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(ovals) => vals.cmp(ovals),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Tup(vals) => {
                match other {
                    Self::Tup(ovals) => vals.cmp(&ovals),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Blob(vals) => {
                match other {
                    Self::Blob(ovals) => vals.cmp(ovals),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(oset) => set.cmp(oset),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) |
                    Self::Blob(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(omap) => map.cmp(omap),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) |
                    Self::Blob(_) |
                    Self::Set(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Data(dref) => {
                match other {
                    Self::Data(oref) => dref.cmp(oref),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) |
                    Self::Blob(_) |
                    Self::Set(_) |
                    Self::Map(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Ver(ver) => {
                let (maj, min, pat, rel, bld) = &**ver;
                match other {
                    // semver precedence, then the text, so only identical versions are equal
                    Self::Ver(over) => { let (omaj, omin, opat, orel, obld) = &**over; semver::total_cmp((*maj, *min, *pat, rel.as_deref(), bld.as_deref()), (*omaj, *omin, *opat, orel.as_deref(), obld.as_deref())) },
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) |
                    Self::Blob(_) |
                    Self::Set(_) |
                    Self::Map(_) |
                    Self::Data(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
            Self::Promise(id, _) => {
                match other {
                    Self::Promise(pid, _) => id.cmp(pid),
                    Self::Void |
                    Self::Bool(_) |
                    Self::Num(_) |
                    Self::Str(_) |
                    Self::Prompt(_) |
                    Self::Obj(_) |
                    Self::Fn(_) |
                    Self::List(_) |
                    Self::Tup(_) |
                    Self::Blob(_) |
                    Self::Set(_) |
                    Self::Ver(..) |
                    Self::Map(_) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            },
        }
    }
}
impl PartialEq for Val {
    fn eq(&self, other: &Self) -> bool {
        match self {
            Self::Void => {
                match other {
                    Self::Void => true,
                    _ => false,
                }
            },
            Self::Null => {
                match other {
                    Self::Null => true,
                    _ => false,
                }
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(oval) => val == oval,
                    _ => false,
                }
            },
            Self::Obj(nref) => {
                match other {
                    Self::Obj(oref) => nref == oref,
                    _ => false,
                }
            },
            Self::Blob(vals) => {
                match other {
                    Self::Blob(ovals) => vals == ovals,
                    _ => false
                }
            },
            Self::Data(dref) => {
                match other {
                    Self::Data(oref) => dref == oref,
                    _ => false,
                }
            },
            Self::Fn(dref) => {
                match other {
                    Self::Fn(oref) => dref == oref,
                    _ => false,
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(oval) => val == oval,
                    _ => false,
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(oval) => val == oval,
                    _ => false,
                }
            },
            Self::Prompt(val) => {
                match other {
                    Self::Prompt(oval) => val.to_string() == oval.to_string(),
                    _ => false,
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(ovals) => vals == ovals,
                    _ => false,
                }
            },
            Self::Tup(vals) => {
                match other {
                    Self::Tup(ovals) => vals == ovals,
                    _ => false,
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(oset) => set == oset,
                    _ => false,
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(omap) => map == omap,
                    _ => false,
                }
            },
            Self::Ver(ver) => {
                let (maj, min, pat, rel, bld) = &**ver;
                match other {
                    Self::Ver(over) => {
                        let (omaj, omin, opat, orel, obld) = &**over;
                        let mut cmp = maj.cmp(omaj);
                        if cmp == Ordering::Equal {
                            cmp = min.cmp(omin);
                            if cmp == Ordering::Equal {
                                cmp = pat.cmp(opat);
                                if cmp == Ordering::Equal {
                                    cmp = rel.cmp(orel);
                                    if cmp == Ordering::Equal {
                                        cmp = bld.cmp(obld);
                                    }
                                }
                            }
                        }
                        cmp.is_eq()
                    },
                    _ => false,
                }
            },
            Self::Promise(id, _) => {
                match other {
                    Self::Promise(pid, _) => id == pid,
                    _ => false,
                }
            },
        }
    }
}
impl Eq for Val {}

impl ToString for Val {
    fn to_string(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Void => "void".to_owned(),
            Self::Str(val) => val.to_string(),
            Self::Prompt(prompt) => prompt.to_string(),
            Self::Bool(val) => val.to_string(),
            Self::Num(val) => val.to_string(),
            Self::List(val) => format!("{val:?}"),
            Self::Tup(val) => format!("tup({val:?})"),
            Self::Map(map) => format!("{map:?}"),
            Self::Set(set) => format!("{set:?}"),
            Self::Obj(nref) => nref.to_string(),
            Self::Fn(dref) => format!("fn({dref})"),
            Self::Data(dref) => format!("data({dref})"),
            Self::Promise(pid, _) => format!("promise({pid})"),
            Self::Blob(blob) => format!("blob({} bytes)", blob.len()),
            Self::Ver(ver) => {
                let (maj, min, pat, rel, build) = &**ver;
                let mut major_str = format!("{maj}");
                if *maj < 0 { major_str = "*".to_string(); }
                let mut minor_str = format!("{min}");
                if *min < 0 { minor_str = "*".to_string(); }
                let mut patch_str = format!("{pat}");
                if *pat < 0 { patch_str = "*".to_string(); }

                let mut res = format!("{major_str}.{minor_str}.{patch_str}");
                if let Some(release) = rel {
                    res.push_str(&format!("-{release}"));
                }
                if let Some(build) = build {
                    res.push_str(&format!("+{build}"));
                }
                res
            }
        }
    }
}

impl Val {
    /// A version: major, minor, patch (-1 for a wildcard), pre-release, and build.
    pub fn version(major: i32, minor: i32, patch: i32, release: Option<ArcStr>, build: Option<ArcStr>) -> Self {
        Self::Ver(Box::new((major, minor, patch, release, build)))
    }

    #[inline(always)]
    /// Is void value?
    pub fn void(&self) -> bool {
        match self {
            Self::Void => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is null value?
    pub fn null(&self) -> bool {
        match self {
            Self::Null => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is empty value (null or void)?
    pub fn empty(&self) -> bool {
        match self {
            Self::Null | Self::Void => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is bool value?
    pub fn bool(&self) -> bool {
        match self {
            Self::Bool(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is number value?
    pub fn number(&self) -> bool {
        match self {
            Self::Num(_) => true,
            _ => false,
        }
    }

    #[inline]
    /// Is int value?
    pub fn is_int(&self) -> bool {
        match self {
            Self::Num(num) => {
                match num {
                    Num::Int(_) => true,
                    _ => false,
                }
            },
            _ => false,
        }
    }

    #[inline]
    /// Is float value?
    pub fn is_float(&self) -> bool {
        match self {
            Self::Num(num) => {
                match num {
                    Num::Float(_) | Num::Units(..) => true,
                    _ => false,
                }
            },
            _ => false,
        }
    }

    #[inline]
    /// Is units value (has units and they aren't undefined)?
    pub fn is_units(&self) -> bool {
        match self {
            Self::Num(num) => {
                match num {
                    Num::Units(_, u) => u.has_units() && !u.is_undefined(),
                    _ => false,
                }
            },
            _ => false,
        }
    }

    #[inline(always)]
    /// Is str value?
    pub fn str(&self) -> bool {
        match self {
            Self::Str(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is prompt value?
    pub fn prompt(&self) -> bool {
        match self {
            Self::Prompt(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is semver value?
    pub fn ver(&self) -> bool {
        match self {
            Self::Ver(..) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is obj value?
    pub fn obj(&self) -> bool {
        match self {
            Self::Obj(_) => true,
            _ => false,
        }
    }

    #[inline]
    /// Try extracting an obj value.
    pub fn try_obj(&self) -> Option<NodeRef> {
        match self {
            Self::Obj(nref) => Some(nref.clone()),
            _ => None,
        }
    }

    #[inline(always)]
    /// Is fn value?
    pub fn func(&self) -> bool {
        match self {
            Self::Fn(_) => true,
            _ => false,
        }
    }

    #[inline]
    /// Try extracting a function value (with what an arrow captured).
    pub fn try_func(&self) -> Option<FnRef> {
        match self {
            Self::Fn(dref) => Some(dref.clone()),
            _ => None,
        }
    }

    #[inline(always)]
    /// Is data value?
    pub fn data(&self) -> bool {
        match self {
            Self::Data(_) => true,
            _ => false,
        }
    }

    #[inline]
    /// Try extracting an data value.
    pub fn try_data(&self) -> Option<DataRef> {
        match self {
            Self::Data(dref) => Some(dref.clone()),
            _ => None,
        }
    }

    #[inline]
    /// Try getting a data reference value.
    pub fn try_data_or_func(&self) -> Option<DataRef> {
        match self {
            Self::Data(dref) => Some(dref.clone()),
            Self::Fn(func) => Some(func.dref.clone()),
            _ => None,
        }
    }

    #[inline(always)]
    /// Is blob value?
    pub fn blob(&self) -> bool {
        match self {
            Self::Blob(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is list value?
    pub fn list(&self) -> bool {
        match self {
            Self::List(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is tup value?
    pub fn tup(&self) -> bool {
        match self {
            Self::Tup(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is map value?
    pub fn map(&self) -> bool {
        match self {
            Self::Map(_) => true,
            _ => false,
        }
    }

    #[inline(always)]
    /// Is set value?
    pub fn set(&self) -> bool {
        match self {
            Self::Set(_) => true,
            _ => false,
        }
    }

    #[inline]
    /// Is this value equal to the data reference?
    /// Used for GC, etc.
    pub fn is_data_ref(&self, data: &DataRef) -> bool {
        match self {
            Self::Data(dref) => dref == data,
            Self::Fn(func) => &func.dref == data,
            _ => false,
        }
    }

    #[inline]
    /// Is this value a promise?
    pub fn promise(&self) -> bool {
        match self {
            Self::Promise(..) => true,
            _ => false,
        }
    }

    #[inline]
    /// Try extracting the promise value PID & type.
    pub fn try_promise(&self) -> Option<(SId, Type)> {
        match self {
            Self::Promise(pid, ty) => Some((pid.clone(), (**ty).clone())),
            _ => None,
        }
    }

    /// Value type?
    /// If true, this val should be cloned in variables instead of referenced.
    pub fn val_type(&self) -> bool {
        match self {
            Self::Bool(_) |
            Self::Str(_) |
            Self::Obj(_) |
            Self::Data(_) |
            Self::Fn(_) |
            Self::Null |
            Self::Void |
            Self::Num(_) |
            Self::Ver(..) |
            Self::Blob(_) |
            Self::Promise(..) => true,
            
            Self::Tup(_) |
            Self::Map(_) |
            Self::Set(_) |
            Self::Prompt(_) | // treat prompts like collections
            Self::List(_) => false,
        }
    }

    /// Try getting a number value.
    pub fn try_num(&mut self) -> Option<&mut Num> {
        match &mut *self {
            Self::Num(num) => {
                Some(num)
            },
            _ => None
        }
    }

    /// A copy of this value that shares nothing with it: lists, maps, sets, and tuples (nested too) are rebuilt,
    /// so changing the copy in place never changes this value. Objects, functions, and data stay references
    /// (nothing is added to the graph, unlike `deep_copy`).
    pub fn detached(&self) -> Self {
        match self {
            Self::List(vals) => Self::List(Box::new(vals.iter().map(|val| Item::new(val.read().detached())).collect())),
            Self::Tup(vals) => Self::Tup(Box::new(vals.iter().map(|val| Item::new(val.read().detached())).collect())),
            Self::Set(set) => Self::Set(set.iter().map(|val| Item::new(val.read().detached())).collect()),
            Self::Map(map) => Self::Map(map.iter().map(|(k, v)| (Item::new(k.read().detached()), Item::new(v.read().detached()))).collect()),
            other => other.clone(),
        }
    }

    /// Deep copy this value. A copy of a sealed object is sealed the same way (see `Graph::carry_seals`).
    pub fn deep_copy(&self, graph: &mut Graph, context: Option<NodeRef>) -> Self {
        match self {
            Self::List(vals) => {
                let mut new_list = Vector::default();
                for val in vals.iter() {
                    new_list.push_back(Item::new(val.read().deep_copy(graph, context.clone())));
                }
                Self::List(Box::new(new_list))
            },
            Self::Map(map) => {
                let mut new_map = OrdMap::default();
                for (k, v) in map {
                    new_map.insert(Item::new(k.read().deep_copy(graph, context.clone())), Item::new(v.read().deep_copy(graph, context.clone())));
                }
                Self::Map(new_map)
            },
            Self::Tup(tup) => {
                let mut new_tup = Vector::default();
                for val in tup.iter() {
                    new_tup.push_back(Item::new(val.read().deep_copy(graph, context.clone())));
                }
                Self::Tup(Box::new(new_tup))
            },
            Self::Set(set) => {
                let mut new_set = OrdSet::default();
                for val in set {
                    new_set.insert(Item::new(val.read().deep_copy(graph, context.clone())));
                }
                Self::Set(new_set)
            },
            Self::Fn(dref) => {
                if let Some(context) = context {
                    let mut clone = None;
                    if let Some(data) = dref.data(&graph) {
                        let mut name = data.name.clone();
                        if data.nodes.contains(&context) {
                            // If inserting on the same node, make sure the names don't collide
                            name = SId::from(&format!("{}_{}", name.as_ref(), crate::model::random_string(4)));
                        }

                        clone = Some(Data {
                            id: Default::default(),
                            name,
                            nodes: Default::default(),
                            data: data.data.clone(),
                            dirty: Default::default(),
                        });
                    }
                    if let Some(mut clone) = clone {
                        clone.data = clone.data.deep_copy(graph, Some(context.clone()));
                        if let Some(copy) = graph.insert_data(&context, clone) {
                            Self::Fn(FnRef::new(copy, dref.captured.clone())) // a copied arrow keeps what it captured
                        } else {
                            Self::Null
                        }
                    } else {
                        Self::Null
                    }
                } else {
                    Self::Null
                }
            },
            Self::Data(dref) => {
                if let Some(context) = context {
                    let mut clone = None;
                    if let Some(data) = dref.data(&graph) {
                        let mut name = data.name.clone();
                        if data.nodes.contains(&context) {
                            // If inserting on the same node, make sure the names don't collide
                            name = SId::from(&format!("{}_{}", name.as_ref(), crate::model::random_string(4)));
                        }

                        clone = Some(Data {
                            id: Default::default(),
                            name,
                            nodes: Default::default(),
                            data: data.data.clone(),
                            dirty: Default::default(),
                        });
                    }
                    if let Some(mut clone) = clone {
                        clone.data = clone.data.deep_copy(graph, Some(context.clone()));
                        if let Some(dref) = graph.insert_data(&context, clone) {
                            Self::Data(dref)
                        } else {
                            Self::Null
                        }
                    } else {
                        Self::Null
                    }
                } else {
                    Self::Null
                }
            },
            Self::Obj(nref) => {
                // deep copy an object (the copies are listed, so the outermost one carries their seals)
                begin_copy();
                let mut name = SId::default();
                let mut parent = context;
                let mut attributes = FxHashMap::default();
                let mut children = Vec::new();
                let mut data = Vec::new();
                
                if let Some(node) = nref.node(&graph) {
                    if parent.is_none() && node.parent.is_some() {
                        parent = node.parent.clone();
                    }
                    attributes = node.attributes.clone();
                    name = node.name.clone();
                    children = node.children.iter().cloned().collect();
                    for (_, v) in &node.data {
                        data.push(v.clone());
                    }
                }
                
                let node = Node {
                    id: Default::default(),
                    name,
                    parent: None,
                    children: Default::default(),
                    data: Default::default(),
                    attributes,
                    dirty: Default::default(),
                    holders: FieldHolders::None, // a new copy (its fields are added below)
                    stamp: crate::model::shape::new_stamp(),
                };
                let obj = graph.insert_stof_node(node, parent.clone());
                COPIES.with(|copies| copies.borrow_mut().1.push((nref.clone(), obj.clone())));

                // Deep copy all children (each original child -> its copy)
                let mut copies: FxHashMap<NodeRef, NodeRef> = FxHashMap::default();
                for child in children {
                    if let Self::Obj(copy) = Self::Obj(child.clone()).deep_copy(graph, Some(obj.clone())) {
                        copies.insert(child, copy);
                    }
                }

                // Deep copy all data and put back on obj
                for dref in data {
                    // A field for one of the original's child objects points at that child's copy (copied above),
                    // never at a second copy of it
                    let mut child_field = None;
                    if let Some(field) = graph.get_stof_data::<Field>(&dref) {
                        if let Some(copy) = field.value.try_obj().and_then(|child| copies.get(&child)) {
                            let value = field.value.with_val(Self::Obj(copy.clone()));
                            let name = dref.data_name(graph).map(|name| name.to_string()).unwrap_or_default();
                            child_field = Some((name, Field { value, attributes: field.attributes.clone() }, copy.clone()));
                        }
                    }
                    if let Some((name, field, copy)) = child_field {
                        if let Some(field_ref) = graph.insert_stof_data(&obj, name, Box::new(field), None) {
                            graph.add_field_holder(&copy, Some(&field_ref));
                        }
                        continue;
                    }

                    // Skip fields that are for child nodes
                    if let Some(parent) = &parent {
                        if let Some(field) = graph.get_stof_data::<Field>(&dref) {
                            if let Some(field_obj) = field.value.try_obj() {
                                if field_obj.child_of(graph, parent) {
                                    continue;
                                }
                            }
                        }
                    }

                    let mut clone = None;
                    if let Some(data) = dref.data(&graph) {
                        clone = Some(Data {
                            id: Default::default(),
                            name: data.name.clone(),
                            nodes: Default::default(),
                            data: data.data.clone(),
                            dirty: Default::default(),
                        });
                    }
                    if let Some(mut clone) = clone {
                        clone.data = clone.data.deep_copy(graph, Some(obj.clone()));
                        graph.insert_data(&obj, clone);
                    }
                }

                end_copy(graph);
                Self::Obj(obj)
            },
            _ => {
                self.clone()
            }
        }
    }


    /*****************************************************************************
     * Drop.
     *****************************************************************************/
    
    /// Drop data in this val (this is like a heap).
    /// Only remove if a primitive val allocated in the graph (node, field, func, etc..)
    pub fn drop_data(&self, graph: &mut Graph) {
        match self {
            Self::Obj(nref) => {
                graph.remove_node(nref, false);
            },
            Self::Data(dref) => {
                graph.remove_data(dref, None);
            },
            Self::Fn(dref) => {
                graph.remove_data(dref, None);
            },
            _ => {}
        }
    }


    /*****************************************************************************
     * Types.
     *****************************************************************************/
    
    /// Get the generic type for this value.
    pub fn gen_type(&self) -> Type {
        match self {
            Self::Void => Type::Void,
            Self::Null => Type::Null,
            Self::Num(num) => Type::Num(num.gen_type()),
            Self::Str(_) => Type::Str,
            Self::Prompt(_) => Type::Prompt,
            Self::Blob(_) => Type::Blob,
            Self::Data(_) => Type::Data(DATA),
            Self::Obj(_) => Type::Obj(SId::from(&OBJ)),
            Self::Fn(_) => Type::Fn,
            Self::Ver(..) => Type::Ver,
            Self::List(_) => Type::List,
            Self::Tup(vals) => {
                let mut types = vector![];
                for val in vals.iter() { types.push_back(val.read().gen_type()); }
                Type::Tup(types)
            },
            Self::Map(_) => Type::Map,
            Self::Set(_) => Type::Set,
            Self::Bool(_) => Type::Bool,
            Self::Promise(_, ty) => Type::Promise(ty.clone()),
        }
    }

    /// Get the complex type for this value.
    /// This only applies to data and objects, otherwise it is the same as gen_type.
    pub fn spec_type(&self, graph: &Graph) -> Type {
        match self {
            Self::Data(dref) => {
                if !dref.core_data(graph) { // non-core data are custom complex data types defined outside of this crate
                    if let Some(tagname) = dref.tagname(graph) {
                        return Type::Data(tagname.into());
                    }
                }
                Type::Data(DATA)
            },
            Self::Obj(nref) => {
                let mut prototypes = Prototype::prototype_nodes(graph, nref, false);
                if prototypes.len() == 1 {
                    return Type::Obj(prototypes.pop().unwrap());
                } else if prototypes.len() > 1 {
                    let mut types = vector![];
                    for ty in prototypes { types.push_back(Type::Obj(ty)); }
                    return Type::Union(types);
                }
                Type::Obj(SId::from(&OBJ))
            },
            Self::Num(num) => Type::Num(num.ntype()),
            _ => self.gen_type()
        }
    }

    /// A function value's signature type (Ex. `fn(int, str) -> str`), with the types as the function declares them.
    pub fn fn_signature(&self, graph: &Graph) -> Option<Type> {
        let Self::Fn(func) = self else { return None; };
        let func = graph.get_stof_data::<Func>(&func.dref)?;
        Some(Type::FnSig(func.params.iter().map(|param| param.param_type.clone()).collect(), Box::new(func.return_type.clone())))
    }

    #[inline]
    /// Is this value of a type?
    pub fn is_type(&self, target: &Type, graph: &Graph) -> bool {
        // the usual answers, without making the value's types (a tuple's is its items')
        match (self, target) {
            (_, Type::Unknown) |
            (Self::Str(_), Type::Str) |
            (Self::Bool(_), Type::Bool) |
            (Self::List(_), Type::List) |
            (Self::Map(_), Type::Map) |
            (Self::Set(_), Type::Set) |
            (Self::Blob(_), Type::Blob) |
            (Self::Fn(_), Type::Fn) |
            (Self::Ver(_), Type::Ver) |
            (Self::Prompt(_), Type::Prompt) => return true,
            (Self::Num(Num::Int(_)), Type::Num(NumT::Int)) |
            (Self::Num(Num::Float(_)), Type::Num(NumT::Float)) => return true,
            // a number and a number type: its general type or its own (with units), as the types compare
            (Self::Num(num), Type::Num(numt)) => return num.gen_type().eq(numt) || num.ntype().eq(numt),
            // not-null (Ex. `str!`): null never is; anything else is when it's of the type inside
            (Self::Null, Type::NotNull(_)) => return false,
            (_, Type::NotNull(inner)) => return self.is_type(inner, graph),
            _ => {}
        }
        &self.gen_type() == target || &self.spec_type(graph) == target
    }

    /// Is this value an instance of a prototype?
    pub fn instance_of(&self, other: &NodeRef, graph: &Graph) -> Result<bool, Error> {
        if let Some(obj) = self.try_obj() {
            if &obj == other { return Ok(true); }
            // up the object's prototype chain (one prototype each at most); a chain that comes back to one already
            // passed ends there
            let mut passed: Vec<NodeRef> = Vec::new();
            let mut current = Prototype::prototype_node(graph, &obj);
            while let Some(proto) = current {
                if &proto == other { return Ok(true); }
                if passed.contains(&proto) { break; }
                current = Prototype::prototype_node(graph, &proto);
                passed.push(proto);
            }
            return Ok(false);
        }
        Err(Error::CastVal(Type::Null, Type::Null))
    }

    /// Cast this value to a different type.
    /// A cast that isn't possible fails with "cannot cast <from> to <to>".
    pub fn cast(&mut self, target: &Type, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        match self.cast_value(target, graph, context) {
            Err(Error::NotImplemented) => Err(Error::CastVal(self.spec_type(graph), target.clone())),
            res => res,
        }
    }

    fn cast_value(&mut self, target: &Type, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        // Cast object must come before type check here due to "obj" type
        if self.obj() {
            return self.cast_object(target, graph, context);
        }
        if self.is_type(target, &graph) {
            return Ok(());
        }
        match target {
            Type::Union(types) => {
                for ty in types {
                    match self.cast(ty, graph, context.clone()) {
                        Ok(_) => return Ok(()),
                        Err(_) => {}
                    }
                }
                return Err(Error::CastVal(self.spec_type(graph), target.clone()));
            },
            Type::NotNull(t) => {
                if self.null() {
                    return Err(Error::CastVal(self.spec_type(graph), target.clone()));
                }
                return self.cast(t.deref(), graph, context);
            },
            Type::FnSig(params, ret) => {
                // a function fits a signature when it's compatible (Type::fits_fn); built-in library functions and
                // anything else only fit the general `fn`
                let dref = match &*self {
                    Self::Fn(func) => Some(func.dref.clone()),
                    Self::Data(dref) => Some(dref.clone()), // function data (as with a cast to `fn`)
                    _ => None,
                };
                if let Some(dref) = dref {
                    if let Some(func) = graph.get_stof_data::<Func>(&dref) {
                        // object type names become prototypes: the signature's from where it's used, the
                        // function's from where it's defined
                        let mut func_params = func.params.iter().map(|param| (param.param_type.clone(), param.default.is_some())).collect::<Vec<_>>();
                        let mut func_ret = func.return_type.clone();
                        let owner = dref.data_nodes(graph).into_iter().next();
                        for (ty, _) in func_params.iter_mut() { ty.obj_to_proto(graph, owner.clone()); }
                        func_ret.obj_to_proto(graph, owner);
                        let mut params = params.clone();
                        let mut ret = ret.as_ref().clone();
                        for ty in params.iter_mut() { ty.obj_to_proto(graph, context.clone()); }
                        ret.obj_to_proto(graph, context.clone());

                        if Type::fits_fn(&params, &ret, &func_params, &func_ret, graph) {
                            if self.data() { *self = Self::Fn(dref.into()); }
                            return Ok(());
                        }
                        let actual = Type::FnSig(func_params.into_iter().map(|(ty, _)| ty).collect(), Box::new(func_ret));
                        return Err(Error::CastVal(actual, target.clone()));
                    }
                }
                return Err(Error::CastVal(self.spec_type(graph), target.clone()));
            },
            _ => {}
        }
        match self {
            Self::Blob(blob) => {
                match target {
                    Type::List => {
                        crate::runtime::memory::check_elements(graph.max_memory, blob.len(), crate::runtime::memory::ELEMENT_COST)?;
                        *self = Self::List(Box::new(blob.iter().map(|byte| Item::new(Self::Num(Num::Int((*byte) as i64)))).collect()));
                        Ok(())
                    },
                    Type::Str => {
                        match str::from_utf8(&blob) {
                            Ok(val) => {
                                *self = Self::Str(val.into());
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    Type::Prompt => {
                        match str::from_utf8(&blob) {
                            Ok(val) => {
                                *self = Self::Prompt(Box::new(val.into()));
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::List(values) => {
                match target {
                    Type::Set => {
                        let mut set = OrdSet::new();
                        while !values.is_empty() { set.insert(values.pop_front().unwrap()); }
                        *self = Self::Set(set);
                        Ok(())
                    },
                    Type::Blob => {
                        let mut blob: Vec<u8> = Vec::new();
                        while !values.is_empty() {
                            if let Some(val) = values.pop_front() {
                                match val.read().deref() {
                                    Self::Num(num) => {
                                        let res: Result<u8, _> = num.int().try_into();
                                        if res.is_err() { return Err(Error::CastVal(self.spec_type(graph), target.clone())); }
                                        blob.push(res.unwrap());
                                    },
                                    _ => return Err(Error::CastVal(self.spec_type(graph), target.clone()))
                                }
                            }
                        }
                        *self = Self::Blob(blob.into());
                        Ok(())
                    },
                    Type::Tup(types) => {
                        let tup = Self::Tup(values.clone());
                        if tup.gen_type() == Type::Tup(types.clone()) {
                            *self = tup;
                            return Ok(());
                        }
                        if values.len() == types.len() {
                            for i in 0..values.len() {
                                values[i].write().cast(&types[i], graph, context.clone())?;
                            }
                            *self = Self::Tup(values.clone());
                            return Ok(());
                        }
                        Err(Error::CastVal(self.spec_type(graph), target.clone()))
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Bool(val) => {
                match target {
                    Type::Num(num) => {
                        let v = *val as i64;
                        match num {
                            NumT::Int => *self = Self::Num(Num::Int(v)),
                            NumT::Float => *self = Self::Num(Num::Float(v as f64)),
                            NumT::Units(units) => *self = Self::Num(Num::Units(v as f64, *units)),
                        }
                        Ok(())
                    },
                    Type::Str => {
                        *self = Self::Str(ArcStr::from(val.to_string()));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Fn(dref) => {
                match target {
                    Type::Data(inner) => {
                        if inner != &DATA && inner != &literal!("Fn") {
                            Err(Error::NotImplemented)
                        } else {
                            *self = Self::Data(dref.dref.clone());
                            Ok(())
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Data(dref) => {
                match target {
                    Type::Data(tagname) => {
                        if tagname == &DATA {
                            Ok(())
                        } else if let Some(dtn) = dref.tagname(&graph) {
                            if tagname == &dtn {
                                Ok(())
                            } else {
                                Err(Error::CastVal(self.spec_type(graph), target.clone()))
                            }
                        } else {
                            Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    Type::Fn => {
                        if dref.type_of::<Func>(graph) {
                            *self = Self::Fn(dref.clone().into());
                            Ok(())
                        } else {
                            Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Null => Ok(()),
            Self::Num(num) => {
                match target {
                    Type::Bool => {
                        *self = Self::Bool(num.truthy());
                        Ok(())
                    },
                    Type::Str => {
                        *self = Self::Str(num.print().into());
                        Ok(())
                    },
                    Type::Num(numt) => {
                        *self = Self::Num(num.cast(*numt));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match target {
                    Type::List => {
                        crate::runtime::memory::check_elements(graph.max_memory, val.len(), crate::runtime::memory::ELEMENT_COST)?;
                        let mut list = Vector::new();
                        for char in val.as_str().chars() {
                            list.push_back(Item::new(Self::Str(char.to_string().into())));
                        }
                        *self = Self::List(Box::new(list));
                        Ok(())
                    },
                    Type::Set => {
                        crate::runtime::memory::check_elements(graph.max_memory, val.len(), crate::runtime::memory::ELEMENT_COST)?;
                        let mut set = OrdSet::new();
                        for char in val.as_str().chars() {
                            set.insert(Item::new(Self::Str(char.to_string().into())));
                        }
                        *self = Self::Set(set);
                        Ok(())
                    },
                    Type::Blob => {
                        *self = Self::Blob(Bytes::copy_from_slice(str::as_bytes(&val)));
                        Ok(())
                    },
                    Type::Bool => {
                        *self = Self::Bool(val.len() > 0);
                        Ok(())
                    },
                    Type::Ver => {
                        if let Some(ver) = semver::parse_ver(&val) {
                            *self = ver;
                            Ok(())
                        } else {
                            Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    Type::Num(_) => {
                        match number(&val) {
                            Ok((rest, mut res)) => {
                                if rest.len() > 0 {
                                    // didn't parse the entire string, so error
                                    return Err(Error::CastVal(self.spec_type(graph), target.clone()));
                                }

                                res.cast(target, graph, context)?; // get the number into the right type, no matter the string
                                *self = res;
                                Ok(())
                            },
                            Err(_) => Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    Type::Prompt => {
                        *self = Self::Prompt(Box::new(Prompt::from(&*val)));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Prompt(prompt) => {
                match target {
                    Type::Str => {
                        *self = Self::Str(prompt.to_string().into());
                        Ok(())
                    },
                    Type::List => {
                        let text = prompt.to_string();
                        crate::runtime::memory::check_elements(graph.max_memory, text.len(), crate::runtime::memory::ELEMENT_COST)?;
                        let mut list = Vector::new();
                        for char in text.as_str().chars() {
                            list.push_back(Item::new(Self::Str(char.to_string().into())));
                        }
                        *self = Self::List(Box::new(list));
                        Ok(())
                    },
                    Type::Set => {
                        let mut set = OrdSet::new();
                        for char in prompt.to_string().as_str().chars() {
                            set.insert(Item::new(Self::Str(char.to_string().into())));
                        }
                        *self = Self::Set(set);
                        Ok(())
                    },
                    Type::Blob => {
                        *self = Self::Blob(Bytes::copy_from_slice(str::as_bytes(&prompt.to_string())));
                        Ok(())
                    },
                    Type::Bool => {
                        *self = Self::Bool(prompt.to_string().len() > 0);
                        Ok(())
                    },
                    Type::Ver => {
                        if let Some(ver) = semver::parse_ver(&prompt.to_string()) {
                            *self = ver;
                            Ok(())
                        } else {
                            Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    Type::Num(_) => {
                        match number(&prompt.to_string()) {
                            Ok((rest, mut res)) => {
                                if rest.len() > 0 {
                                    // didn't parse the entire string, so error
                                    return Err(Error::CastVal(self.spec_type(graph), target.clone()));
                                }

                                res.cast(target, graph, context)?; // get the number into the right type, no matter the string
                                *self = res;
                                Ok(())
                            },
                            Err(_) => Err(Error::CastVal(self.spec_type(graph), target.clone()))
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Ver(..) => {
                match target {
                    Type::Str => {
                        *self = Self::Str(self.to_string().into());
                        Ok(())
                    },
                    Type::Ver => Ok(()),
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Tup(values) => {
                match target {
                    Type::Tup(types) => {
                        if values.len() == types.len() {
                            for i in 0..values.len() {
                                values[i].write().cast(&types[i], graph, context.clone())?;
                            }
                            return Ok(());
                        }
                        Err(Error::CastVal(self.spec_type(graph), target.clone()))
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match target {
                    Type::List => {
                        let mut list = Vector::new();
                        for val in set.iter() {
                            list.push_back(val.clone());
                        }
                        *self = Self::List(Box::new(list));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Promise(_, ptype) => {
                match target {
                    Type::Promise(optype) => {
                        *ptype = optype.clone();
                    },
                    _ => {
                        *ptype = Box::new(target.clone());
                    }
                }
                Ok(())
            },
            _ => Err(Error::NotImplemented)
        }
    }
    fn cast_object(&self, target: &Type, graph: &mut Graph, context: Option<NodeRef>) -> Result<(), Error> {
        // Get the object we are casting
        let obj = self.try_obj().unwrap(); // will err if not done right

        // Get the target type in terms of prototypes
        let mut target = target.clone();
        target.obj_to_proto(graph, context.clone());

        match target {
            Type::Union(types) => {
                let mut objects = Vec::new();
                let mut seen_unknown = false;
                for cast_type in &types {
                    match cast_type {
                        Type::Obj(proto_id) => {
                            if self.instance_of(&proto_id, graph)? {
                                return Ok(());
                            } else {
                                objects.push(Type::Obj(proto_id.clone()));
                            }
                        },
                        Type::NotNull(t) => {
                            match &**t {
                                Type::Obj(proto_id) => {
                                    if self.instance_of(&proto_id, graph)? {
                                        return Ok(());
                                    } else {
                                        objects.push(Type::Obj(proto_id.clone()));
                                    }
                                },
                                Type::Unknown => {
                                    seen_unknown = true;
                                },
                                _ => {}
                            }
                        },
                        Type::Unknown => {
                            seen_unknown = true; // if all else fails, just ok
                        },
                        _ => {}
                    }
                }
                for object in objects {
                    let res = self.cast_object(&object, graph, context.clone());
                    if res.is_ok() {
                        return Ok(());
                    }
                }
                if seen_unknown {
                    return Ok(());
                }
                Err(Error::CastVal(self.spec_type(graph), Type::Union(types)))
            },
            Type::Obj(proto_id) => {
                if proto_id == SId::from(&OBJ) {
                    return Ok(()); // no need to cast to general type as it always works
                }
                if !proto_id.node_exists(graph) {
                    return Err(Error::ObjectCastProtoDne);
                }
                // code confined to part of the document (see model::seal::Confine) can only use types it may read
                if !graph.confined_reaches(&proto_id) {
                    let name = proto_id.node(graph).map(|node| node.name.to_string()).unwrap_or_default();
                    return Err(Error::Sealed(format!("this sealed part can't use the type '{name}': it's outside what the part may reach")));
                }
                if !self.instance_of(&proto_id, graph)? {
                    // Remove all current prototypes from the object and add the new one
                    let existing_prototypes = Prototype::prototype_refs(graph, &obj);
                    for dref in existing_prototypes { graph.remove_data(&dref, Some(obj.clone())); }
                    graph.insert_stof_data(&obj, PROTOTYPE_DATA_NAME, Box::new(Prototype { node: proto_id.clone() }), None);
                
                    // Perform field initializations and checks for the type
                    // the object's fields before any are added (by name: a map only for a bigger object)
                    let obj_fields = Field::field_list(graph, &obj);
                    let obj_index: Option<FxHashMap<&str, &DataRef>> = if obj_fields.len() > 8 {
                        Some(obj_fields.iter().map(|(name, dref)| (name.as_str(), dref)).collect())
                    } else {
                        None
                    };
                    let obj_field = |name: &str| match &obj_index {
                        Some(index) => index.get(name).copied(),
                        None => obj_fields.iter().find(|(field, _)| field == name).map(|(_, dref)| dref),
                    };
                    'proto_loop: for (fname, fref) in Field::field_list(graph, &proto_id) {
                        let mut field_value = None;
                        let mut field_attributes = None;
                        if let Some(field) = graph.get_stof_data::<Field>(&fref) {
                            if field.attributes.contains_key("type_ignore") {
                                continue 'proto_loop;
                            }
                            field_value = Some(field.value.clone()); // shallow
                            field_attributes = Some(field.attributes.clone());
                        }
                        if let Some(field_value) = field_value {
                            if let Some(existing) = obj_field(&fname) {
                                let mut existing_value = None;
                                if let Some(field) = graph.get_stof_data::<Field>(existing) {
                                    existing_value = Some(field.value.clone());
                                }
                                if let Some(mut existing_value) = existing_value {
                                    let field_type;
                                    if let Some(ty) = &field_value.vtype {
                                        field_type = ty.clone();
                                    } else {
                                        field_type = field_value.spec_type(graph).into();
                                    }
                                    if existing_value.spec_type(graph) != *field_type {
                                        existing_value.cast(&field_type, graph, context.clone())?;
                                    } else if let Some(field_obj) = field_value.try_obj() {
                                        if let Some(existing_obj) = existing_value.try_obj() {
                                            let target = Type::Obj(field_obj);
                                            Self::Obj(existing_obj).cast(&target, graph, context.clone())?;
                                        }
                                    }
                                    if let Some(field) = graph.get_mut_stof_data::<Field>(existing) {
                                        field.value = existing_value;
                                        if let Some(attrs) = field_attributes {
                                            for (k, v) in attrs {
                                                if !field.attributes.contains_key(&k) {
                                                    field.attributes.insert(k, v);
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                // an object is copied into the new object and cast too, before its copies are sealed
                                // like the type's (Graph::carry_seals: a sealed copy can't be moved or given a type)
                                begin_copy();
                                let copied = if field_value.try_obj().is_some() {
                                    field_value.deep_copy(graph, Some(obj.clone()))
                                } else {
                                    field_value.deep_copy(graph, context.clone())
                                };
                                let cast = match (copied.try_obj(), field_value.try_obj()) {
                                    (Some(copy), Some(ty)) => Self::Obj(copy).cast(&Type::Obj(ty), graph, context.clone()),
                                    _ => Ok(()),
                                };
                                end_copy(graph);
                                cast?;

                                let field = Field::new(copied, field_attributes);
                                graph.insert_stof_data(&obj, &fname, Box::new(field), None);
                            }
                        }
                    }
                }
                Ok(())
            },
            Type::NotNull(t) => {
                if self.null() {
                    return Err(Error::CastVal(self.spec_type(graph), Type::NotNull(t.clone())));
                }
                self.cast_object(t.deref(), graph, context)
            },
            Type::Unknown => {
                Ok(())
            },
            _ => Err(Error::CastVal(self.spec_type(graph), target.clone()))
        }
    }

    /// Library name for this value.
    pub fn lib_name(&self, graph: &Graph) -> ArcStr {
        // the library for the value's kind, without making its type (a tuple's type is its items' types)
        match self {
            Self::Void | Self::Null => literal!("Empty"),
            Self::Bool(_) => literal!("Bool"),
            Self::Num(_) => literal!("Num"),
            Self::Str(_) => literal!("Str"),
            Self::Ver(..) => literal!("Ver"),
            Self::Obj(_) => literal!("Obj"),
            Self::Fn(_) => literal!("Fn"),
            Self::List(_) => literal!("List"),
            Self::Tup(_) => literal!("Tup"),
            Self::Map(_) => literal!("Map"),
            Self::Set(_) => literal!("Set"),
            Self::Blob(_) => literal!("Blob"),
            Self::Prompt(_) => literal!("Prompt"),
            Self::Promise(..) => literal!("Promise"),
            Self::Data(dref) => {
                if let Some(data) = dref.data(graph) {
                    if !data.core_data() { return data.tagname().into(); }
                }
                literal!("Data")
            },
        }
    }


    /*****************************************************************************
     * Boolean.
     *****************************************************************************/
    
    /// Is this value truthy?
    pub fn truthy(&self) -> bool {
        match self {
            Self::Void |
            Self::Null => false,
            Self::Str(v) => v.len() > 0,
            Self::Bool(v) => *v,
            Self::Num(v) => v.truthy(),
            _ => true,
        }
    }

    /// Merge this value with another.
    /// Collision of values.
    pub fn collide(&mut self, other: &Self) {
        match self {
            Self::Void |
            Self::Null => *self = other.clone(),
            Self::Tup(_) |
            Self::Obj(_) |
            Self::Num(_) |
            Self::Blob(_) |
            Self::Fn(_) |
            Self::Data(_) |
            Self::Str(_) |
            Self::Prompt(_) |
            Self::Ver(..) |
            Self::Promise(..) |
            Self::Bool(_) => {
                if self != other {
                    match other {
                        Self::List(vals) => {
                            let mut v = vals.clone();
                            v.push_front(Item::new(self.clone()));
                            *self = Val::List(v);
                        },
                        Self::Set(set) => {
                            let mut v = set.clone();
                            v.insert(Item::new(self.clone()));
                            *self = Val::Set(v);
                        },
                        _ => {
                            *self = Val::List(Box::new(vector![Item::new(self.clone()), Item::new(other.clone())]));
                        }
                    }
                }
            },
            Val::List(vals) => {
                match other {
                    Val::List(ovals) => {
                        vals.append(*ovals.clone());
                    },
                    _ => {
                        vals.push_back(Item::new(other.clone()));
                    }
                }
            },
            Val::Set(set) => {
                match other {
                    Val::Set(oset) => {
                        *set = set.clone().union(oset.clone());
                    },
                    _ => {
                        set.insert(Item::new(other.clone()));
                    }
                }
            },
            Val::Map(map) => {
                match other {
                    Val::Map(omap) => {
                        for (k, v) in omap {
                            if let Some(existing_val) = map.get_mut(k) {
                                existing_val.write().collide(&v.read());
                            } else {
                                map.insert(k.clone(), v.clone());
                            }
                        }
                    },
                    _ => {
                        *self = Val::List(Box::new(vector![Item::new(self.clone()), Item::new(other.clone())]));
                    }
                }
            },
        }
    }

    /// Runtime equality?
    pub fn equal(&self, other: &Self) -> Result<Self, Error> {
        // versions: the same precedence and build (a ver and a version string compare as versions, either way)
        if let Some((order, same_build)) = ver_order(self, other) { return Ok((order.is_eq() && same_build).into()); }
        match self {
            Self::Fn(dref) =>{
                match other {
                    Self::Data(odref) => {
                        return Ok((&dref.dref == odref).into());
                    },
                    _ => {}
                }
            },
            Self::Data(dref) => {
                match other {
                    Self::Fn(odref) => {
                        return Ok((dref == &odref.dref).into());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Ok((self == other).into())
    }

    /// Runtime not equals?
    pub fn not_equal(&self, other: &Self) -> Result<Self, Error> {
        let eq = self.equal(other)?;
        Ok((!eq.truthy()).into())
    }

    /// Runtime greater than another value?
    pub fn gt(&self, other: &Self, graph: &Graph) -> Result<Self, Error> {
        if let Some((order, _)) = ver_order(self, other) { return Ok(order.is_gt().into()); } // semver precedence
        match self {
            Self::List(_) |
            Self::Tup(_) |
            Self::Data(_) |
            Self::Fn(_) |
            Self::Promise(..) |
            Self::Void |
            Self::Null => Ok(false.into()),
            Self::Blob(blob) => {
                match other {
                    Self::Blob(other_blob) => Ok(Self::Bool(blob.len() > other_blob.len())),
                    _ => Ok(Self::Bool(false))
                }
            },
            Self::Obj(nref) => {
                match other {
                    Self::Obj(onref) => {
                        // nref is a parent of onref and not the same node?
                        Ok((onref.child_of(graph, nref) && onref != nref).into())
                    },
                    _ => Ok(false.into())
                }
            },
            Self::Bool(v) => {
                Self::Num(Num::Int(*v as i64)).gt(other, graph)
            },
            Self::Num(val) => {
                match other {
                    Self::Num(oval) => {
                        Ok(Self::Bool(val.gt(oval)))
                    },
                    Self::Bool(ov) => {
                        Ok(Self::Bool(val.int() > *ov as i64))
                    },
                    _ => Ok(Self::Bool(false))
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(oval) => Ok(Self::Bool(val > oval)),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Prompt(val) => {
                match other {
                    Self::Prompt(oval) => Ok(Self::Bool(val.to_string() > oval.to_string())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(omap) => Ok(Self::Bool(map.len() > omap.len())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(oset) => Ok(Self::Bool(set.len() > oset.len())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Ver(..) => Ok(Self::Bool(false)), // compared with something that isn't a version

        }
    }

    /// Runtime less than another value?
    pub fn lt(&self, other: &Self, graph: &Graph) -> Result<Self, Error> {
        if let Some((order, _)) = ver_order(self, other) { return Ok(order.is_lt().into()); } // semver precedence
        match self {
            Self::List(_) |
            Self::Tup(_) |
            Self::Data(_) |
            Self::Fn(_) |
            Self::Promise(..) |
            Self::Void |
            Self::Null => Ok(true.into()),
            Self::Blob(blob) => {
                match other {
                    Self::Blob(other_blob) => Ok(Self::Bool(blob.len() < other_blob.len())),
                    _ => Ok(Self::Bool(false))
                }
            },
            Self::Obj(onref) => {
                match other {
                    Self::Obj(nref) => {
                        // nref is a parent of onref and not the same node?
                        Ok((onref.child_of(graph, nref) && onref != nref).into())
                    },
                    _ => Ok(false.into())
                }
            },
            Self::Bool(v) => {
                Self::Num(Num::Int(*v as i64)).lt(other, graph)
            },
            Self::Num(val) => {
                match other {
                    Self::Num(oval) => {
                        Ok(Self::Bool(val.lt(oval)))
                    },
                    Self::Bool(ov) => {
                        Ok(Self::Bool(val.int() < *ov as i64))
                    },
                    _ => Ok(Self::Bool(false))
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(oval) => Ok(Self::Bool(val < oval)),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Prompt(val) => {
                match other {
                    Self::Prompt(oval) => Ok(Self::Bool(val.to_string() < oval.to_string())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(omap) => Ok(Self::Bool(map.len() < omap.len())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(oset) => Ok(Self::Bool(set.len() < oset.len())),
                    _ => Ok(Self::Bool(false)),
                }
            },
            Self::Ver(..) => Ok(Self::Bool(false)), // compared with something that isn't a version

        }
    }

    /// Runtime greater or equal?
    pub fn gte(&self, other: &Self, graph: &Graph) -> Result<Self, Error> {
        if let Some((order, _)) = ver_order(self, other) { return Ok(order.is_ge().into()); } // precedence (builds don't count)
        let res = self.gt(other, graph)?;
        if res.truthy() { return Ok(res); }
        self.equal(other)
    }

    /// Runtime less than or equal?
    pub fn lte(&self, other: &Self, graph: &Graph) -> Result<Self, Error> {
        if let Some((order, _)) = ver_order(self, other) { return Ok(order.is_le().into()); } // precedence (builds don't count)
        let res = self.lt(other, graph)?;
        if res.truthy() { return Ok(res); }
        self.equal(other)
    }


    /*****************************************************************************
     * Ops.
     *****************************************************************************/
    
    /// Add a value to this value.
    pub fn add(&mut self, other: Self, graph: &mut Graph) -> Result<(), Error> {
        if other.empty() { return Ok(()); }
        match &mut *self {
            Self::Null |
            Self::Void => {
                *self = other;
                Ok(())
            },
            Self::Blob(blob) => {
                match other {
                    Self::Blob(other) => {
                        let vec = blob.iter().chain(other.iter()).copied().collect::<Vec<_>>();
                        *self = Self::Blob(vec.into());
                        Ok(())
                    },
                    Self::Str(other) => {
                        *self = Self::Str(format!("{}{other}", self.print(&graph)).into());
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(other) => {
                        *self = Self::Bool(*val && other);
                        Ok(())
                    },
                    Self::Num(num) => {
                        let res;
                        if *val {
                            res = num.add(&Num::Int(1));
                        } else {
                            res = num;
                        }
                        *self = Self::Num(res);
                        Ok(())
                    },
                    Self::Str(other) => {
                        *self = Self::Str(format!("{}{}", val, other).into());
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(other) => {
                        *self = Self::Str(format!("{val}{other}").into());
                        Ok(())
                    },
                    _ => {
                        *self = Self::Str(format!("{val}{}", other.print(&graph)).into());
                        Ok(())
                    }
                }
            },
            Self::Prompt(prompt) => {
                match other {
                    Self::Prompt(other) => {
                        prompt.prompts.push_back(*other);
                        Ok(())
                    },
                    Self::Str(other) => {
                        prompt.prompts.push_back(Prompt::from(other));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(other) => {
                        *val = val.add(&other);
                        Ok(())
                    },
                    Self::Str(other) => {
                        match number(&other) {
                            Ok((rest, res)) => {
                                if rest.len() > 0 {
                                    *self = Self::Str(format!("{}{other}", self.print(&graph)).into());
                                    return Ok(());
                                }

                                self.add(res, graph)?;
                                Ok(())
                            },
                            Err(_) => {
                                *self = Self::Str(format!("{}{other}", self.print(&graph)).into());
                                Ok(())
                            }
                        }
                    },
                    Self::Bool(other) => {
                        if other {
                            *val = val.add(&Num::Int(1));
                        }
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(other) => {
                        vals.append(*other);
                        Ok(())
                    },
                    Self::Tup(other) => {
                        vals.append(*other);
                        Ok(())
                    },
                    Self::Set(set) => {
                        for val in set {
                            vals.push_back(val);
                        }
                        Ok(())
                    },
                    _ => {
                        vals.push_back(Item::new(other));
                        Ok(())
                    }
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(other) => {
                        for (k, v) in other {
                            map.insert(k, v);
                        }
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(other) => {
                        for val in other { set.insert(val); }
                        Ok(())
                    },
                    Self::List(other) => {
                        for val in *other { set.insert(val); }
                        Ok(())
                    },
                    _ => {
                        set.insert(Item::new(other));
                        Ok(())
                    }
                }
            },
            _ => Err(Error::NotImplemented)
        }
    }

    /// Subtract value from this value.
    pub fn sub(&mut self, other: Self, graph: &mut Graph) -> Result<(), Error> {
        if other.empty() { return Ok(()); }
        match &mut *self {
            Self::Null |
            Self::Void => {
                *self = other;
                Ok(())
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(other) => {
                        *val = *val ^ other;
                        Ok(())
                    },
                    Self::Num(num) => {
                        let res;
                        if *val {
                            res = Num::Int(1).sub(&num);
                        } else {
                            res = num.mul(&Num::Int(-1));
                        }
                        *self = Self::Num(res);
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(other) => {
                        *self = Self::Str(val.replace(other.as_str(), "").into());
                        Ok(())
                    },
                    _ => {
                        *self = Self::Str(val.replace(&other.print(&graph), "").into());
                        Ok(())
                    }
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(other) => {
                        *self = Self::Num(val.sub(&other));
                        Ok(())
                    },
                    Self::Str(other) => {
                        match number(&other) {
                            Ok((rest, res)) => {
                                if rest.len() > 0 {
                                    return Err(Error::NotImplemented);
                                }

                                self.sub(res, graph)?;
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    Self::Bool(other) => {
                        if other {
                            *val = val.sub(&Num::Int(1));
                        }
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(other) => {
                        for (k, _v) in other {
                            map.remove(&k);
                        }
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(other) => {
                        for val in other { set.remove(&val); }
                        Ok(())
                    },
                    Self::List(other) => {
                        for val in *other { set.remove(&val); }
                        Ok(())
                    },
                    _ => {
                        set.remove(&Item::new(other));
                        Ok(())
                    }
                }
            },
            _ => Err(Error::NotImplemented)
        }
    }

    /// Multiply this value with another.
    pub fn mul(&mut self, other: Self, graph: &mut Graph) -> Result<(), Error> {
        if other.empty() { return Ok(()); }
        match self {
            Self::Null |
            Self::Void => {
                *self = other;
                Ok(())
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(other) => {
                        *val = *val || other;
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(other) => {
                        *val = format!("{val}{other}").into();
                        Ok(())
                    },
                    Self::Num(num) => {
                        let times = num.int().max(0) as usize;
                        crate::runtime::memory::check_elements(graph.max_memory, times, val.len())?;
                        let mut other = String::with_capacity(times * val.len());
                        for _ in 0..times {
                            other.push_str(&val);
                        }
                        *val = other.into();
                        Ok(())
                    },
                    _ => {
                        *val = format!("{val}{}", other.print(&graph)).into();
                        Ok(())
                    }
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(other) => {
                        *val = val.mul(&other);
                        Ok(())
                    },
                    Self::Str(other) => {
                        match number(&other) {
                            Ok((rest, res)) => {
                                if rest.len() > 0 {
                                    return Err(Error::NotImplemented);
                                }

                                self.mul(res, graph)?;
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    Self::Bool(other) => {
                        if other {
                            *val = val.mul(&Num::Int(1));
                        } else {
                            *val = val.mul(&Num::Int(0)); // keep units, etc.
                        }
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(other) => {
                        let mut s = OrdSet::new();
                        for val in vals.iter() { s.insert(val.clone()); }
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        
                        *self = Self::Set(s.intersection(os));
                        Ok(())
                    },
                    Self::Set(set) => {
                        let mut os = OrdSet::new();
                        for val in vals.iter() { os.insert(val.clone()); }
                        *self = Self::Set(os.intersection(set));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(other) => {
                        *self = Self::Map(map.clone().intersection(other));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(other) => {
                        *self = Self::Set(set.clone().intersection(other));
                        Ok(())
                    },
                    Self::List(other) => {
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        *self = Self::Set(set.clone().intersection(os));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            _ => Err(Error::NotImplemented)
        }
    }

    /// Divide two values.
    pub fn div(&mut self, other: Self, graph: &mut Graph) -> Result<(), Error> {
        if other.empty() { return Ok(()); }
        match self {
            Self::Null |
            Self::Void => {
                *self = other;
                Ok(())
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(other) => {
                        *val = *val && other;
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(other) => {
                        let vec = val.split(other.as_str()).collect::<Vec<&str>>();
                        let mut new = Vector::new();
                        for v in vec {
                            new.push_back(Item::new(v.into()));
                        }
                        *self = Self::List(Box::new(new));
                        Ok(())
                    },
                    _ => {
                        *val = format!("{val}{}", other.print(&graph)).into();
                        Ok(())
                    }
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(other) => {
                        *val = val.div(&other);
                        Ok(())
                    },
                    Self::Str(other) => {
                        match number(&other) {
                            Ok((rest, res)) => {
                                if rest.len() > 0 {
                                    return Err(Error::NotImplemented);
                                }

                                self.div(res, graph)?;
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(other) => {
                        let mut s = OrdSet::new();
                        for val in vals.iter() { s.insert(val.clone()); }
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        
                        *self = Self::Set(s.union(os));
                        Ok(())
                    },
                    Self::Set(set) => {
                        let mut os = OrdSet::new();
                        for val in vals.iter() { os.insert(val.clone()); }
                        *self = Self::Set(os.union(set));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(other) => {
                        *self = Self::Map(map.clone().union(other));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(other) => {
                        *self = Self::Set(set.clone().union(other));
                        Ok(())
                    },
                    Self::List(other) => {
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        *self = Self::Set(set.clone().union(os));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            _ => Err(Error::NotImplemented)
        }
    }

    /// Modulus two values.
    pub fn rem(&mut self, other: Self, graph: &mut Graph) -> Result<(), Error> {
        if other.empty() { return Ok(()); }
        match self {
            Self::Null |
            Self::Void => {
                *self = other;
                Ok(())
            },
            Self::Bool(val) => {
                match other {
                    Self::Bool(other) => {
                        *val = *val && other;
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Str(val) => {
                match other {
                    Self::Str(other) => {
                        let vec = val.split(other.as_str()).collect::<Vec<&str>>();
                        let mut new = Vector::new();
                        for v in vec {
                            new.push_back(Item::new(v.into()));
                        }
                        *self = Self::List(Box::new(new));
                        Ok(())
                    },
                    _ => {
                        *val = format!("{val}{}", other.print(&graph)).into();
                        Ok(())
                    }
                }
            },
            Self::Num(val) => {
                match other {
                    Self::Num(other) => {
                        *val = val.rem(&other);
                        Ok(())
                    },
                    Self::Str(other) => {
                        match number(&other) {
                            Ok((rest, res)) => {
                                if rest.len() > 0 {
                                    return Err(Error::NotImplemented);
                                }

                                self.rem(res, graph)?;
                                Ok(())
                            },
                            Err(_) => Err(Error::NotImplemented)
                        }
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::List(vals) => {
                match other {
                    Self::List(other) => {
                        let mut s = OrdSet::new();
                        for val in vals.iter() { s.insert(val.clone()); }
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        
                        *self = Self::Set(s.symmetric_difference(os));
                        Ok(())
                    },
                    Self::Set(set) => {
                        let mut os = OrdSet::new();
                        for val in vals.iter() { os.insert(val.clone()); }
                        *self = Self::Set(os.symmetric_difference(set));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Map(map) => {
                match other {
                    Self::Map(other) => {
                        *self = Self::Map(map.clone().symmetric_difference(other));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            Self::Set(set) => {
                match other {
                    Self::Set(other) => {
                        *self = Self::Set(set.clone().symmetric_difference(other));
                        Ok(())
                    },
                    Self::List(other) => {
                        let mut os = OrdSet::new();
                        for val in *other { os.insert(val); }
                        *self = Self::Set(set.clone().symmetric_difference(os));
                        Ok(())
                    },
                    _ => Err(Error::NotImplemented)
                }
            },
            _ => Err(Error::NotImplemented)
        }
    }

    /// Bitwise AND operation.
    pub fn bit_and(&mut self, other: Self) -> Result<(), Error> {
        match &mut *self {
            Self::Num(num) => {
                match other {
                    Self::Num(onum) => {
                        *num = num.bit_and(&onum);
                        return Ok(());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Err(Error::NotImplemented)
    }

    /// Bitwise OR operation.
    pub fn bit_or(&mut self, other: Self) -> Result<(), Error> {
        match self {
            Self::Num(num) => {
                match other {
                    Self::Num(onum) => {
                        *num = num.bit_or(&onum);
                        return Ok(());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Err(Error::NotImplemented)
    }

    /// Bitwise XOR operation.
    pub fn bit_xor(&mut self, other: Self) -> Result<(), Error> {
        match self {
            Self::Num(num) => {
                match other {
                    Self::Num(onum) => {
                        *num = num.bit_xor(&onum);
                        return Ok(());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Err(Error::NotImplemented)
    }

    /// Bitwise SHIFT LEFT operation.
    pub fn bit_shl(&mut self, other: Self) -> Result<(), Error> {
        match self {
            Self::Num(num) => {
                match other {
                    Self::Num(onum) => {
                        *num = num.bit_shl(&onum);
                        return Ok(());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Err(Error::NotImplemented)
    }

    /// Bitwise SHIFT RIGHT operation.
    pub fn bit_shr(&mut self, other: Self) -> Result<(), Error> {
        match self {
            Self::Num(num) => {
                match other {
                    Self::Num(onum) => {
                        *num = num.bit_shr(&onum);
                        return Ok(());
                    },
                    _ => {}
                }
            },
            _ => {}
        }
        Err(Error::NotImplemented)
    }


    /*****************************************************************************
     * Print & Debug.
     *****************************************************************************/
    
    /// Print this value (pretty).
    pub fn print(&self, graph: &Graph) -> String {
        match self {
            Self::Num(_) |
            Self::Void |
            Self::Null |
            Self::Str(_) |
            Self::Prompt(_) |
            Self::Bool(_) |
            Self::Ver(..) |
            Self::Fn(_) |
            Self::Blob(_) => self.to_string(),
            Self::Promise(..) |
            Self::Data(_) => self.spec_type(graph).rt_type_of(graph).to_string(),
            Self::Map(map) => {
                let mut res = String::default();
                let mut first = true;
                for (key, val) in map {
                    let key_str;
                    if key.read().str() { key_str = format!("\"{}\"", key.read().print(graph)); }
                    else { key_str = key.read().print(graph); }
                    
                    let val_str;
                    if val.read().str() { val_str = format!("\"{}\"", val.read().print(graph)); }
                    else { val_str = val.read().print(graph); }

                    if first {
                        res.push_str(&format!("({} -> {})", key_str, val_str));
                        first = false;
                    } else {
                        res.push_str(&format!(", ({} -> {})", key_str, val_str));
                    }
                }
                format!("{{{}}}", res)
            },
            Self::Set(set) => {
                let mut res = String::default();
                let mut first = true;
                for val in set {
                    let val_str;
                    if val.read().str() { val_str = format!("\"{}\"", val.read().print(graph)); }
                    else { val_str = val.read().print(graph); }

                    if first {
                        res.push_str(&val_str);
                        first = false;
                    } else {
                        res.push_str(&format!(", {}", val_str));
                    }
                }
                format!("{{{}}}", res)
            },
            Self::List(vals) => {
                let mut res = String::default();
                let mut first = true;
                for val in vals.iter() {
                    let val_str;
                    if val.read().str() { val_str = format!("\"{}\"", val.read().print(graph)); }
                    else { val_str = val.read().print(graph); }

                    if first {
                        res.push_str(&val_str);
                        first = false;
                    } else {
                        res.push_str(&format!(", {}", val_str));
                    }
                }
                format!("[{}]", res)
            },
            Self::Tup(vals) => {
                let mut res = String::default();
                let mut first = true;
                for val in vals.iter() {
                    let val_str;
                    if val.read().str() { val_str = format!("\"{}\"", val.read().print(graph)); }
                    else { val_str = val.read().print(graph); }

                    if first {
                        res.push_str(&val_str);
                        first = false;
                    } else {
                        res.push_str(&format!(", {}", val_str));
                    }
                }
                format!("({})", res)
            },
            Self::Obj(nref) => {
                let value = json_value_from_node(graph, nref);
                if let Ok(str) = serde_json::to_string(&value) {
                    str
                } else {
                    self.to_string()
                }
            },
        }
    }

    /// Debug print.
    pub fn debug(&self, graph: &Graph) -> String {
        match self {
            Self::Obj(nref) => {
                if let Some(node) = nref.node(graph) {
                    return node.dump(graph, 0, true);
                }
            },
            Self::Blob(bytes) => {
                let string = format!("{bytes:?}");
                return format!("|{}|", string.trim_start_matches('[').trim_end_matches(']'));
            },
            _ => {}
        }
        self.to_string()
    }


    /*****************************************************************************
     * Max & Min.
     *****************************************************************************/
    
    /// Get the max value from this value.
    pub fn maximum(&self, graph: &Graph) -> Result<Self, Error> {
        match self {
            Self::List(vals) | Self::Tup(vals) => Self::fold_max(vals.iter().map(|val| val.read().clone()), graph),
            Self::Set(set) => Self::fold_max(set.iter().map(|val| val.read().clone()), graph),
            _ => Ok(self.clone()),
        }
    }

    /// Get the min value from this value.
    pub fn minimum(&self, graph: &Graph) -> Result<Self, Error> {
        match self {
            Self::List(vals) | Self::Tup(vals) => Self::fold_min(vals.iter().map(|val| val.read().clone()), graph),
            Self::Set(set) => Self::fold_min(set.iter().map(|val| val.read().clone()), graph),
            _ => Ok(self.clone()),
        }
    }

    /// Is this a NaN number?
    pub fn is_nan(&self) -> bool {
        match self {
            Self::Num(num) => num.nan(),
            _ => false,
        }
    }

    /// The larger of two values (max). NaN propagates, like JS Math.max: any NaN makes the result NaN.
    /// Ties keep the first value.
    pub fn max_of(first: Self, second: Self, graph: &Graph) -> Result<Self, Error> {
        if first.is_nan() { return Ok(first); }
        if second.is_nan() { return Ok(second); }
        if first.empty() { return Ok(second); } // null/void are skipped
        if second.empty() { return Ok(first); }
        Ok(if second.gt(&first, graph)?.truthy() { second } else { first })
    }

    /// The smaller of two values (min). NaN propagates, like JS Math.min: any NaN makes the result NaN.
    /// Ties keep the first value.
    pub fn min_of(first: Self, second: Self, graph: &Graph) -> Result<Self, Error> {
        if first.is_nan() { return Ok(first); }
        if second.is_nan() { return Ok(second); }
        if first.empty() { return Ok(second); } // null/void are skipped
        if second.empty() { return Ok(first); }
        Ok(if second.lt(&first, graph)?.truthy() { second } else { first })
    }

    fn fold_max(vals: impl Iterator<Item = Self>, graph: &Graph) -> Result<Self, Error> {
        let mut res = Self::Void;
        for val in vals { res = Self::max_of(res, val, graph)?; }
        Ok(res)
    }

    fn fold_min(vals: impl Iterator<Item = Self>, graph: &Graph) -> Result<Self, Error> {
        let mut res = Self::Null;
        for val in vals { res = Self::min_of(res, val, graph)?; }
        Ok(res)
    }
}


/// Two values compared as versions, when one is a `ver` and the other a `ver` or a string that parses as one:
/// their semver precedence (a wildcard part matching any number), and whether their builds are the same.
fn ver_order(a: &Val, b: &Val) -> Option<(Ordering, bool)> {
    if !matches!(a, Val::Ver(..)) && !matches!(b, Val::Ver(..)) { return None; }
    let (Some(Val::Ver(a)), Some(Val::Ver(b))) = (semver::as_ver(a), semver::as_ver(b)) else { return None };
    let ((a0, a1, a2, a_pre, a_build), (b0, b1, b2, b_pre, b_build)) = (*a, *b);
    Some((semver::cmp_precedence((a0, a1, a2, a_pre.as_deref()), (b0, b1, b2, b_pre.as_deref())), a_build == b_build))
}


#[cfg(test)]
mod size_tests {
    use super::Val;

    #[test]
    /// Every value is moved and copied as a `Val`, so its size is the cost of every load, store, and op: large, rare
    /// payloads are boxed (a list's or tuple's items, a version, a promise's type, a prompt) to keep it near its common
    /// variants.
    fn val_stays_small() {
        assert!(std::mem::size_of::<Val>() <= 40, "Val is {} bytes", std::mem::size_of::<Val>());
    }

    #[test]
    /// A variable is copied onto the stack and into scopes all the time: its value (held in place, or a shared cell,
    /// in the space of a value), a shared type, and flags.
    fn variable_stays_small() {
        assert!(std::mem::size_of::<crate::runtime::Variable>() <= 56, "Variable is {} bytes", std::mem::size_of::<crate::runtime::Variable>());
    }
}
