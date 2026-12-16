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

use std::{any::Any, mem::swap};
use rustc_hash::FxHashSet;
use crate::model::{Data, Graph, Node, SId, SPath};


/// Type alias for SId for readability when referencing a node.
pub type NodeRef = SId;
impl NodeRef {
    #[inline(always)]
    /// Node exists at this ref?
    pub fn node_exists(&self, graph: &Graph) -> bool {
        crate::model::shape::read_node(self);
        graph.nodes.contains_key(self)
    }

    #[inline(always)]
    /// Get a node.
    pub fn node<'a>(&self, graph: &'a Graph) -> Option<&'a Node> {
        crate::model::shape::read_node(self);
        graph.nodes.get(self)
    }

    #[inline(always)]
    /// Get a mutable node.
    pub fn node_mut<'a>(&self, graph: &'a mut Graph) -> Option<&'a mut Node> {
        // anything about an object can change what a name finds through it
        let node = graph.nodes.get_mut(self)?;
        node.stamp = crate::model::shape::new_stamp();
        Some(node)
    }

    /// Node name.
    pub fn node_name(&self, graph: &Graph) -> Option<SId> {
        if let Some(node) = self.node(graph) {
            Some(node.name.clone())
        } else {
            None
        }
    }

    /// Node parent.
    pub fn node_parent(&self, graph: &Graph) -> Option<NodeRef> {
        if let Some(node) = self.node(graph) {
            node.parent.clone()
        } else {
            None
        }
    }

    /// Node data named.
    pub fn node_data_named<'a>(&self, graph: &'a Graph, name: &str) -> Option<&'a DataRef> {
        if let Some(node) = self.node(graph) {
            node.get_data(name)
        } else {
            None
        }
    }

    #[inline]
    /// Is a root node?
    pub fn is_root(&self, graph: &Graph) -> bool {
        for root in &graph.roots {
            if root == self {
                return true;
            }
        }
        false
    }
    
    /// Root node ref for this ref.
    pub fn root(&self, graph: &Graph) -> Option<NodeRef> {
        if let Some(node) = self.node(graph) {
            if let Some(parent) = &node.parent {
                return parent.root(graph);
            }
            return Some(node.id.clone());
        }
        None
    }

    /// Is this node a child of (or the same as) another node?
    pub fn child_of(&self, graph: &Graph, other: &NodeRef) -> bool {
        if self == other { return true; }
        if let Some(node) = self.node(graph) {
            if let Some(parent) = &node.parent {
                return parent.child_of(graph, other);
            }
        }
        false
    }

    /// Set name of this node.
    pub fn rename_node(&self, graph: &mut Graph, name: impl Into<SId>) -> bool {
        if graph.guarding() && !graph.may_move_node(self) { return false; }
        if let Some(node) = self.node_mut(graph) {
            node.set_name(name.into())
        } else {
            false
        }
    }
    
    /// Child of, but return the distance.
    /// Returns distance if a child, -1 otherwise.
    pub fn child_of_distance(&self, graph: &Graph, other: &NodeRef) -> i32 {
        if self == other { return 0; }

        let mut node_parent = None;
        if let Some(node) = self.node(graph) {
            node_parent = node.parent.clone();
        }

        let mut dist = 0;
        while node_parent.is_some() {
            dist += 1;
            if let Some(np) = &node_parent {
                if np == other {
                    return dist;
                } else if let Some(node) = np.node(graph) {
                    node_parent = node.parent.clone();
                } else {
                    node_parent = None;
                }
            }
        }
        -1
    }

    /// Node path - either IDs or names.
    pub fn node_path(&self, graph: &Graph, names: bool) -> Option<SPath> {
        let mut node = self.node(graph);
        if node.is_some() {
            let mut res = Vec::new();
            let mut seen = FxHashSet::default();
            while node.is_some() {
                let inner = node.unwrap();
                if seen.contains(&inner.id) { break; }

                if names {
                    res.push(inner.name.clone());
                } else {
                    res.push(inner.id.clone());
                }

                seen.insert(inner.id.clone());
                if let Some(parent) = &inner.parent {
                    node = parent.node(graph);
                } else {
                    node = None;
                }
            }
            res.reverse();
            return Some(SPath {
                names,
                path: res,
            });
        }
        None
    }

    /// Distance to another node in the graph.
    /// If a node doesn't exist, -2.
    /// If same node, distance is 0.
    /// Otherwise, distance is the path length from this node to other node.
    pub fn distance_to(&self, graph: &Graph, other: &Self) -> i32 {
        if !self.node_exists(graph) { return -2; }
        if !other.node_exists(graph) { return -2; }
        if self == other { return 0; }

        let (Some(path_a), Some(path_b)) = (self.node_path(graph, false), other.node_path(graph, false)) else { return -1; };
        let mut node_a_id_path = path_a.path;
        let mut node_b_id_path = path_b.path;
        if node_a_id_path.len() < 1 || node_b_id_path.len() < 1 {
            return -1;
        }

        if &node_a_id_path[0] != &node_b_id_path[0] {
            // nodes are in different roots, so add the depths together
            return (node_a_id_path.len() as i32 - 1) + (node_b_id_path.len() as i32 - 1);
        }

        if node_a_id_path.len() > node_b_id_path.len() {
            swap(&mut node_a_id_path, &mut node_b_id_path);
        }

        let mut to_remove = FxHashSet::default();
        let mut last = SId::default();
        for i in 0..node_a_id_path.len() {
            let aid = &node_a_id_path[i];
            let bid = &node_b_id_path[i];
            if aid == bid {
                to_remove.insert(aid.clone());
                last = aid.clone();
            } else {
                break;
            }
        }
        to_remove.remove(&last);

        // Remove the shared ids from each vector
        node_a_id_path.retain(|x| !to_remove.contains(x));
        node_b_id_path.retain(|x| !to_remove.contains(x));

        (node_a_id_path.len() as i32 - 1) + (node_b_id_path.len() as i32 - 1)
    }
}


/// Type alias for SId for readability when referencing data.
pub type DataRef = SId;
impl DataRef {
    #[inline(always)]
    /// Data exists at this ref?
    pub fn data_exists(&self, graph: &Graph) -> bool {
        graph.data.contains_key(self)
    }

    #[inline(always)]
    /// Get data.
    pub fn data<'a>(&self, graph: &'a Graph) -> Option<&'a Data> {
        graph.data.get(self)
    }

    #[inline(always)]
    /// Get a mutable data.
    pub fn data_mut<'a>(&self, graph: &'a mut Graph) -> Option<&'a mut Data> {
        // its objects, name, or definition can change what a name finds on the objects it's on
        let data = graph.data.get(self)?;
        if !data.nodes.is_empty() {
            let nodes = data.nodes.iter().cloned().collect::<Vec<_>>();
            for nref in nodes {
                if let Some(node) = graph.nodes.get_mut(&nref) { node.stamp = crate::model::shape::new_stamp(); }
            }
        }
        graph.data.get_mut(self)
    }

    #[inline]
    /// Mutable data, for a change that can't change what a name finds (see `model::shape`): marking it dirty, or a
    /// field's new value where the assignment itself counts the change (`Variable::set`).
    pub(crate) fn data_mut_quiet<'a>(&self, graph: &'a mut Graph) -> Option<&'a mut Data> {
        graph.data.get_mut(self)
    }

    #[inline]
    /// All of the nodes that reference this data.
    pub fn data_nodes(&self, graph: &Graph) -> FxHashSet<DataRef> {
        if let Some(data) = self.data(graph) {
            data.nodes.clone()
        } else {
            Default::default()
        }
    }

    /// Any available data path.
    pub fn data_any_path(&self, graph: &Graph, sep: &str) -> String {
        if let Some(data) = self.data(graph) {
            for node in &data.nodes {
                if let Some(path) = node.node_path(graph, true) {
                    return path.join(sep);
                }
            }
        }
        Default::default()
    }

    /// Stof data type for this ref.
    pub fn type_of<T: Any>(&self, graph: &Graph) -> bool {
        if let Some(data) = self.data(graph) {
            data.is_type::<T>()
        } else {
            false
        }
    }

    /// Data name.
    pub fn data_name(&self, graph: &Graph) -> Option<SId> {
        if let Some(data) = self.data(graph) {
            Some(data.name.clone())
        } else {
            None
        }
    }

    /// Tagname for this data.
    pub fn tagname(&self, graph: &Graph) -> Option<String> {
        if let Some(data) = self.data(graph) {
            Some(data.tagname())
        } else {
            None
        }
    }

    /// Core data?
    pub fn core_data(&self, graph: &Graph) -> bool {
        if let Some(data) = self.data(graph) {
            data.core_data()
        } else {
            false
        }
    }
}


#[cfg(test)]
mod tests {
    use crate::model::Graph;

    #[test]
    fn distance_to() {
        let mut graph = Graph::default();
        let root = graph.ensure_main_root();
        let base;
        let a;
        {
            base = graph.insert_child("base", &root, false);
            {
                a = graph.insert_child("a", &base, false);
            }
        }
        let another = graph.insert_root("Another");
        let top;
        let b;
        {
            top = graph.insert_child("top", &another, false);
            {
                b = graph.insert_child("b", &top, false);
            }
        }

        assert_eq!(a.distance_to(&graph, &b), 4);
        assert_eq!(b.distance_to(&graph, &a), 4);
        assert_eq!(a.distance_to(&graph, &base), 1);
        assert_eq!(a.distance_to(&graph, &root), 2);
        assert_eq!(b.distance_to(&graph, &top), 1);
        assert_eq!(b.distance_to(&graph, &b), 0);
        assert_eq!(b.distance_to(&graph, &root), 2);
        assert_eq!(top.distance_to(&graph, &base), 2);
    }
}
