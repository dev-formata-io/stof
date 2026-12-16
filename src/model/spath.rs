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
use serde::{Deserialize, Serialize};
use crate::model::{Field, Graph, NodeRef, SId};


/// Const super keyword for paths.
pub const SUPER_STR_KEYWORD: ArcStr = literal!("super");

/// Const self keyword for paths.
pub const SELF_STR_KEYWORD: ArcStr = literal!("self");


#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
/// Path to a Node in a Graph.
pub struct SPath {
    /// Is this a path of names (or IDs)?
    /// If IDs, set to false.
    pub names: bool,
    pub path: Vec<SId>,
}
impl From<(Vec<SId>, bool)> for SPath {
    fn from(value: (Vec<SId>, bool)) -> Self {
        Self {
            names: value.1,
            path: value.0,
        }
    }
}
impl From<(&Vec<SId>, bool)> for SPath {
    fn from(value: (&Vec<SId>, bool)) -> Self {
        Self {
            names: value.1,
            path: value.0.clone(),
        }
    }
}
impl From<(SId, bool)> for SPath {
    fn from(value: (SId, bool)) -> Self {
        Self {
            names: value.1,
            path: vec![value.0],
        }
    }
}
impl SPath {
    /// Create a new path.
    pub fn new(path: Vec<SId>, names: bool) -> Self {
        Self {
            names,
            path
        }
    }

    /// From string path.
    pub fn string(path: &str, names: bool, sep: &str) -> Self {
        let path = path
            .split(sep)
            .into_iter()
            .map(|name| SId::from(name))
            .collect::<Vec<_>>();
        Self {
            names,
            path
        }
    }

    /// Join this path into a single string with a separator.
    pub fn join(&self, sep: &str) -> String {
        self.path.iter()
            .map(|id| id.as_ref())
            .collect::<Vec<&str>>()
            .join(sep)
    }

    /// Named path to a node.
    /// Code confined to part of the document (see `model::seal::Confine`) finds only what it may reach.
    pub fn node(graph: &Graph, path: impl Into<Self>, start: Option<NodeRef>) -> Option<NodeRef> {
        let found = Self::find_node(graph, path, start);
        if graph.confined.is_empty() { return found; }
        found.filter(|node| graph.confined_reaches(node))
    }

    pub(crate) fn find_node(graph: &Graph, path: impl Into<Self>, start: Option<NodeRef>) -> Option<NodeRef> {
        let named_path: Self = path.into();
        if named_path.path.is_empty() {
            return start;
        }
        if !named_path.names {
            return Some(named_path.path[named_path.path.len() - 1].clone());
        }
        Self::walk(graph, start, &named_path.path)
    }

    /// The object at these names from `start` (from a graph root without one), as `node` finds it, before confined
    /// code's limit (see `reachable`). With no names, it's `start`.
    pub fn walk(graph: &Graph, start: Option<NodeRef>, names: &[SId]) -> Option<NodeRef> {
        if names.is_empty() { return start; }
        let mut names = names.iter();
        let mut current = None;
        if let Some(start) = &start {
            current = start.node(graph);
        }
        if current.is_none() {
            let first = names.next().unwrap();
            for root in &graph.roots {
                if let Some(node) = root.node(graph) {
                    if &node.name == first {
                        current = Some(node);
                        break;
                    }
                }
            }
            // Absolute paths only: without a start, the first segment must name a graph root
            // (Ex. "root.a.b", or "Other.x" for a "root Other {..}" root). Nested objects are never
            // found by name alone (use self, super, or a full path).
        }
        for name in names {
            current = Self::step(graph, current?, name);
        }
        current.map(|node| node.id.clone())
    }

    /// One more name of a path, from the object it has reached (see `walk`): a child with the name, the object a
    /// field with the name holds, the parent (by its name, or `super`) or a root with the name, or this object (by its
    /// name, or `self`).
    pub fn step<'a>(graph: &'a Graph, current_node: &'a crate::model::Node, next_name: &SId) -> Option<&'a crate::model::Node> {
        // Look in current node's children
        for child in &current_node.children {
            if let Some(child) = child.node(graph) {
                if &child.name == next_name {
                    return Some(child);
                }
            }
        }

        // Look for a field in the current node with a name that points to another object
        // Children are already handled above, so just look for direct fields
        // This is before parents because it is basically the same as looking for a child
        if let Some(dref) = Field::direct_field(graph, &current_node.id, next_name.as_ref()) {
            if let Some(field) = graph.get_stof_data::<Field>(&dref) {
                if let Some(nref) = field.value.try_obj() {
                    if let Some(node) = nref.node(graph) {
                        return Some(node);
                    }
                }
            }
        }

        // Look at parent
        if let Some(parent) = &current_node.parent {
            if let Some(parent) = parent.node(graph) {
                if next_name.as_str() == &SUPER_STR_KEYWORD || next_name == &parent.name {
                    return Some(parent);
                }
            }
        } else {
            // Look at roots
            for root in &graph.roots {
                if let Some(node) = root.node(graph) {
                    if &node.name == next_name {
                        return Some(node);
                    }
                }
            }
        }

        // Handle self (or duplicate) next
        if next_name.as_str() == &SELF_STR_KEYWORD || &current_node.name == next_name {
            return Some(current_node);
        }
        None
    }

    #[inline]
    /// An object a walk found, if confined code may reach it (as `node` gives it).
    pub fn reachable(graph: &Graph, found: Option<NodeRef>) -> Option<NodeRef> {
        if graph.confined.is_empty() { return found; }
        found.filter(|node| graph.confined_reaches(node))
    }
    
    /// ID path for this named path.
    pub fn to_id_path(&self, graph: &Graph, start: Option<NodeRef>) -> Option<Self> {
        if !self.names {
            Some(self.clone())
        } else if let Some(node) = Self::node(graph, (&self.path, true), start) {
            node.node_path(graph, false)
        } else {
            None
        }
    }

    /// Named path for this ID path.
    pub fn to_name_path(self, graph: &Graph) -> Self {
        if self.names {
            self
        } else {
            let mut names = Vec::new();
            for id in self.path {
                if let Some(node) = id.node(graph) {
                    names.push(node.name.clone());
                }
            }
            Self {
                names: true,
                path: names
            }
        }
    }

    /// Equals.
    /// Will convert to ID paths to see if they are the same if needed.
    pub fn equals(&self, graph: &Graph, other: &Self, start: Option<NodeRef>) -> bool {
        if self.names {
            if other.names {
                let sf = self.to_id_path(graph, start.clone());
                let ot = other.to_id_path(graph, start);
                sf.is_some() && sf == ot
            } else {
                if let Some(sf) = self.to_id_path(graph, start) {
                    return &sf == other;
                }
                false
            }
        } else {
            if other.names {
                if let Some(ot) = other.to_id_path(graph, start) {
                    return &ot == self;
                }
                false
            } else {
                self == other
            }
        }
    }
}


/// Default path is a dot ('.') separated named path.
impl<T: ?Sized + ToString> From<&T> for SPath {
    fn from(value: &T) -> Self {
        let path = value.to_string()
            .split('.')
            .into_iter()
            .map(|name| SId::from(name))
            .collect::<Vec<_>>();
        Self {
            names: true,
            path
        }
    }
}
