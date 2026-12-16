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

use arcstr::{literal, ArcStr};
use indexmap::IndexMap;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use crate::{model::{DataRef, Graph, Node, NodeRef, SPath, StofData, SELF_STR_KEYWORD, SUPER_STR_KEYWORD}, runtime::{Val, Variable}};

/// Marks a field as no export.
/// Used in export formats.
pub const NOEXPORT_FIELD_ATTR: ArcStr = literal!("no-export");

/// Mark an object field as an object only constructor (no field constructor)
pub const NOFIELD_FIELD_ATTR: ArcStr = literal!("no-field");

/// Can the field be viewed outside of its scope?
pub const PRIVATE_FIELD_ATTR: ArcStr = literal!("private");

/// Can this field be set or just read?
pub const READ_ONLY_FIELD_ATTR: ArcStr = literal!("readonly");


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Field.
/// Name specified by the object.
pub struct Field {
    pub value: Variable,
    pub attributes: FxHashMap<String, Val>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDoc {
    pub field: DataRef,
    pub docs: String,
}

#[typetag::serde(name = "Field")]
impl StofData for Field {
    fn core_data(&self) -> bool {
        return true;
    }

    /// Does this data directly reference a node?
    /// If so, and you want this data to be removed when the node is removed, say yes.
    fn hard_node_ref(&self, node: &NodeRef) -> bool {
        // compared in place (called for every field in the graph when an object is dropped)
        matches!(&*self.value.read(), Val::Obj(nref) if nref == node)
    }

    /// Deep copy.
    fn deep_copy(&self, graph: &mut Graph, context: Option<NodeRef>) -> Box::<dyn StofData> {
        // For fields that are objects, there could be a lot of extra allocated memory for this op...
        let copied = self.value.deep_copy(graph, context);
        Box::new(Field {
            value: copied,
            attributes: self.attributes.clone(),
        })
    }
}
#[typetag::serde(name = "FieldDoc")]
impl StofData for FieldDoc {
    fn core_data(&self) -> bool {
        return true;
    }
}
impl FieldDoc {
    /// Field docs on a node.
    pub fn docs(graph: &Graph, node: &NodeRef) -> FxHashMap<DataRef, String> {
        let mut docs = FxHashMap::default();
        if let Some(node) = node.node(graph) {
            for (_, dref) in &node.data {
                if let Some(doc) = graph.get_stof_data::<Self>(dref) {
                    docs.insert(doc.field.clone(), doc.docs.clone());
                }
            }
        }
        docs
    }
}

impl Field {
    /// Create a new field. Its value is always in a shared cell: paths, references (`&self.x`), and hosts reach it.
    pub fn new(value: Variable, attrs: Option<FxHashMap<String, Val>>) -> Self {
        let mut attributes = FxHashMap::default();
        if let Some(attr) = attrs {
            attributes = attr;
        }
        Self {
            value: value.into_shared(),
            attributes
        }
    }

    /// Can set this field?
    pub fn can_set(&self) -> bool {
        !self.attributes.contains_key(READ_ONLY_FIELD_ATTR.as_str())
    }

    /// Can read this field?
    pub fn is_private(&self) -> bool {
        self.attributes.contains_key(PRIVATE_FIELD_ATTR.as_str())
    }

    /// Get a field from a dot separated name path string.
    /// Ex. "root.hello" -> root object with a field named "hello". If hello is an object, a field might get created for it.
    pub fn field_from_path(graph: &mut Graph, path: &str, start: Option<NodeRef>) -> Option<DataRef> {
        // one name (most lookups): the field is on start, which is what an empty path finds (no path to build)
        if !path.is_empty() && !path.contains('.') {
            let node = SPath::node(&graph, SPath::new(Vec::new(), true), start);
            return Self::field_on(graph, node, path);
        }
        let mut spath = SPath::string(path, true, "."); // SPath::from(path) copies the string first
        if spath.path.is_empty() { return None; }
        
        let field_name = spath.path.pop().unwrap();
        let node = SPath::node(&graph, spath, start);
        Self::field_on(graph, node, field_name.as_ref())
    }

    /// The field named `field_name` on the object a path found, if it found one.
    pub(crate) fn field_on(graph: &mut Graph, node: Option<NodeRef>, field_name: &str) -> Option<DataRef> {
        if let Some(node) = node {
            if graph.confined.is_empty() { return Self::field(graph, &node, field_name); }
            // a field found through a parent (Ex. super) lives on that object: confined code reaches only its own,
            // and the field made for it out there (refused) isn't this lookup's failure
            let refused = graph.seals.violation.is_some();
            let found = Self::field(graph, &node, field_name);
            if found.as_ref().is_some_and(|dref| graph.confined_reaches_data(dref)) { return found; }
            if !refused { graph.take_seal_violation(); }
            return None;
        }
        None
    }
    
    #[inline]
    /// Field lookup, but does not create a field for a child node if needed.
    /// This is used for complex node relationships in path finding...
    pub fn direct_field(graph: &Graph, node: &NodeRef, field_name: &str) -> Option<DataRef> {
        if let Some(node) = node.node(graph) {
            if let Some(dref) = node.data.get(field_name) {
                if let Some(field) = graph.get_stof_data::<Self>(dref) {
                    if !field.value.dangling_obj(graph) {
                        return Some(dref.clone());
                    }
                }
            }
        }
        None
    }

    /// The object a field on this node holds, when that object is a child of this node (not a reference to
    /// an object somewhere else). Returns the object and the field's attributes.
    /// Parsing into a node uses this to continue into an existing object instead of creating a new one.
    pub fn child_obj(graph: &Graph, node: &NodeRef, field_name: &str) -> Option<(NodeRef, FxHashMap<String, Val>)> {
        let dref = Self::direct_field(graph, node, field_name)?;
        let field = graph.get_stof_data::<Self>(&dref)?;
        let obj = field.value.try_obj()?;
        let parent = obj.node(graph)?.parent.as_ref()?;
        if parent == node {
            Some((obj, field.attributes.clone()))
        } else {
            None
        }
    }

    /// The field for a child object named `name` that doesn't have one yet (Ex. one an import made), not yet
    /// inserted: a lookup that finds no data by that name makes it, so the child is a field like any other.
    fn lazy_child(graph: &Graph, node: &Node, name: &str) -> Option<Self> {
        for child in &node.children {
            if let Some(child) = child.node(graph) {
                if child.name.as_ref() == name && child.is_field() {
                    let mut attrs = child.attributes.clone();
                    attrs.insert(NOEXPORT_FIELD_ATTR.to_string(), Val::Null); // don't export these lazily created fields
                    let var = Variable::new(graph, true, Val::Obj(child.id.clone()), false);
                    return Some(Self::new(var, Some(attrs)));
                }
            }
        }
        None
    }

    /// Data on this object by name, as `Obj` functions see it (`get`, `set`, `unset`): a field, function, or other
    /// data, or a child object that has no field yet, which gets one (as a path lookup makes). Unlike `field`, it
    /// never looks through a parent or at the object itself.
    pub fn named_data(graph: &mut Graph, node: &NodeRef, name: &str) -> Option<DataRef> {
        let created = {
            let n = node.node(graph)?;
            let existing = n.data.get(name);
            if let Some(dref) = existing {
                // a field whose object is gone gives way to a child object by that name, as in a path lookup
                let dangling = graph.get_stof_data::<Self>(dref).is_some_and(|field| field.value.dangling_obj(graph));
                if !dangling { return Some(dref.clone()); }
            }
            match Self::lazy_child(graph, n, name) {
                Some(field) => field,
                None => return existing.cloned(),
            }
        };
        graph.insert_stof_data(node, name, Box::new(created), None)
    }

    /// Is there data on this object by name (`Obj.contains`), including a child object that has no field yet?
    /// Nothing is created.
    pub fn has_named(graph: &Graph, node: &NodeRef, name: &str) -> bool {
        let Some(n) = node.node(graph) else { return false; };
        n.data.contains_key(name) ||
            n.children.iter().any(|child| child.node(graph).is_some_and(|child| child.name.as_ref() == name && child.is_field()))
    }

    /// Field lookup an a graph from a singular node and name.
    /// Lazily creates a field for a child node if needed.
    pub fn field(graph: &mut Graph, node: &NodeRef, field_name: &str) -> Option<DataRef> {
        let mut created = None;
        let mut self_parent = None;
        let mut self_name = None;
        if let Some(node) = node.node(&graph) {
            if let Some(dref) = node.data.get(field_name) {
                if let Some(field) = graph.get_stof_data::<Self>(dref) {
                    if !field.value.dangling_obj(graph) {
                        return Some(dref.clone());
                    }
                }
            }
            created = Self::lazy_child(graph, node, field_name);

            if created.is_none() {
                // Look for a parent with the field name (that is also a field)
                let mut gp = None;
                if let Some(parent) = &node.parent {
                    if let Some(parent) = parent.node(&graph) {
                        if (parent.name.as_ref() == field_name || field_name == &SUPER_STR_KEYWORD) && parent.is_field() {
                            if let Some(grand) = &parent.parent {
                                if grand.node_exists(&graph) {
                                    gp = Some((grand.clone(), parent.name.clone()));
                                }
                            }
                        }
                    }
                }
                if let Some((gp, field_name)) = gp {
                    return Self::field(graph, &gp, field_name.as_ref());
                }

                // Is this node the thing?
                if (node.name.as_ref() == field_name || field_name == &SELF_STR_KEYWORD) && node.is_field() {
                    if let Some(parent) = &node.parent {
                        if parent.node_exists(graph) {
                            self_parent = Some(parent.clone());
                            self_name = Some(node.name.clone());
                        }
                    }
                }
            }
        }
        if let Some(field) = created {
            if let Some(dref) = graph.insert_stof_data(node, field_name, Box::new(field), None) {
                return Some(dref);
            }
        }
        if let Some(parent) = self_parent {
            if let Some(name) = self_name {
                return Self::field(graph, &parent, name.as_ref());
            }
        }
        None
    }

    /// Get the number of fields on a node.
    pub fn fields_len(graph: &Graph, node: &NodeRef) -> i64 {
        let mut len = 0;
        if let Some(node) = node.node(&graph) {
            let mut seen = FxHashSet::default();
            for (name, dref) in &node.data {
                if let Some(field) = graph.get_stof_data::<Self>(dref) {
                    if !field.value.dangling_obj(graph) {
                        seen.insert(name.as_str());
                        len += 1;
                    }
                }
            }

            for child in &node.children {
                if let Some(child) = child.node(&graph) {
                    if child.is_field() && !seen.contains(child.name.as_ref()) {
                        len += 1;
                        seen.insert(child.name.as_ref());
                    }
                }
            }
        }
        len
    }

    /// Fields at index.
    pub fn fields_at(graph: &mut Graph, node: &NodeRef, index: usize) -> Option<(String, DataRef)> {
        let mut current = 0;
        let mut seen_names = FxHashSet::default();
        let mut to_create = Vec::new();

        if let Some(node) = node.node(&graph) {
            for (name, dref) in &node.data {
                if let Some(field) = graph.get_stof_data::<Self>(dref) {
                    if !field.value.dangling_obj(graph) {
                        if current == index {
                            return Some((name.clone(), dref.clone()));
                        }
                        current += 1;
                        seen_names.insert(name.as_str());
                    }
                }
            }

            for child in &node.children {
                if let Some(child) = child.node(&graph) {
                    if child.is_field() && !seen_names.contains(child.name.as_ref()) {
                        let mut attrs = child.attributes.clone();
                        attrs.insert(NOEXPORT_FIELD_ATTR.to_string(), Val::Null); // don't export these lazily created fields
                        let var = Variable::new(graph, true, Val::Obj(child.id.clone()), false);
                        to_create.push((child.name.clone(), Self::new(var, Some(attrs))));
                    }
                }
            }
        }

        let mut res = None;
        for (name, field) in to_create {
            if let Some(dref) = graph.insert_stof_data(node, name.clone(), Box::new(field), None) {
                if current == index {
                    if res.is_none() { res = Some((name.to_string(), dref)); }
                } else {
                    current += 1;
                }
            }
        }
        
        res
    }
    
    /// Get all fields on a node.
    /// Will create object fields as needed.
    pub fn fields(graph: &mut Graph, node: &NodeRef) -> IndexMap<String, DataRef> {
        let list = Self::field_list(graph, node);
        let mut fields = IndexMap::with_capacity(list.len());
        for (name, dref) in list {
            fields.insert(name, dref);
        }
        fields
    }

    /// The fields on a node, by name, in the same order as `fields` (each name once). Will create object fields as
    /// needed, as `fields` does. A list, without a map to make (most callers go through them in order).
    pub(crate) fn field_list(graph: &mut Graph, node: &NodeRef) -> Vec<(String, DataRef)> {
        let mut fields = Vec::new();
        let mut to_create = Vec::new();

        if let Some(node) = node.node(&graph) {
            // a field (not dangling) by this name on the node: the ones listed here
            let is_field = |name: &str| node.data.get(name).is_some_and(|dref| {
                graph.get_stof_data::<Self>(dref).is_some_and(|field| !field.value.dangling_obj(graph))
            });
            for (name, dref) in &node.data {
                if let Some(field) = graph.get_stof_data::<Self>(dref) {
                    if !field.value.dangling_obj(graph) {
                        fields.push((name.clone(), dref.clone()));
                    }
                }
            }

            for child in &node.children {
                if let Some(child) = child.node(&graph) {
                    if child.is_field() && !is_field(child.name.as_ref()) {
                        let mut attrs = child.attributes.clone();
                        attrs.insert(NOEXPORT_FIELD_ATTR.to_string(), Val::Null); // don't export these lazily created fields
                        let var = Variable::new(graph, true, Val::Obj(child.id.clone()), false);
                        to_create.push((child.name.clone(), Self::new(var, Some(attrs))));
                    }
                }
            }
        }

        let listed = fields.len();
        for (name, field) in to_create {
            if let Some(dref) = graph.insert_stof_data(node, name.clone(), Box::new(field), None) {
                // two children by one name: the last one made is the field, where the first was listed
                if let Some(existing) = fields[listed..].iter_mut().find(|(existing, _)| existing.as_str() == name.as_ref()) {
                    existing.1 = dref;
                } else {
                    fields.push((name.to_string(), dref));
                }
            }
        }
        
        fields
    }
}
