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

use crate::runtime::Item;
use imbl::Vector;
use serde_json::{Map, Number, Value};
use crate::{model::{Field, Graph, NodeRef, NOEXPORT_FIELD_ATTR}, runtime::{Num, Val}};


/// Export a serde_json Value from a node in the graph.
pub(crate) fn json_value_from_node(graph: &Graph, node: &NodeRef) -> Value {
    // code confined to part of the document (see model::seal::Confine) can't see into objects out of its reach
    if !graph.confined_reaches(node) { return Value::Null; }
    let mut map = Map::new();
    if let Some(node) = node.node(graph) {
        for (name, dref) in &node.data {
            if let Some(field) = graph.get_stof_data::<Field>(dref) {
                if !field.attributes.contains_key(NOEXPORT_FIELD_ATTR.as_str()) {
                    // could still be objects... just not child object fields (unles you create another reference...)
                    map.insert(name.to_string(), json_value(graph, field.value.get()));
                }
            }
        }
        for child in &node.children {
            if let Some(child) = child.node(graph) {
                if child.is_field() && !child.attributes.contains_key(NOEXPORT_FIELD_ATTR.as_str()) {
                    map.insert(child.name.to_string(), json_value(graph, Val::Obj(child.id.clone())));
                }
            }
        }
    }
    Value::Object(map)
}

/// A value as a JSON string (Ex. a list in an html attribute).
pub(crate) fn json_string(graph: &Graph, val: Val) -> String {
    serde_json::to_string(&json_value(graph, val)).unwrap_or_default()
}

/// Get a JSON value from a Val.
pub(crate) fn json_value(graph: &Graph, val: Val) -> Value {
    match val {
        Val::Void |
        Val::Null => Value::Null,
        Val::Promise(..) => Value::Null,
        Val::Bool(v) => Value::Bool(v),
        Val::Str(v) => Value::String(v.to_string()),
        Val::Prompt(v) => Value::String(v.to_string()),
        Val::Num(v) => num_value(v),
        Val::Blob(blob) => Value::from_iter(blob.into_iter()),
        Val::Fn(_dref) => Value::Null,
        Val::Data(_dref) => Value::Null, // TODO custom exports
        Val::List(vals) => value_from_array(graph, *vals),
        Val::Tup(vals) => value_from_array(graph, *vals),
        Val::Ver(..) => Value::String(val.to_string()),
        Val::Set(vals) => value_from_array(graph, vals.into_iter().collect()),
        Val::Obj(nref) => json_value_from_node(graph, &nref),
        Val::Map(map) => {
            let mut value = Map::new();
            for (k, v) in map {
                value.insert(k.read().to_string(), json_value(graph, v.read().clone()));
            }
            Value::Object(value)
        },
    }
}

/// Export value from an array of values.
fn value_from_array(graph: &Graph, vals: Vector<Item>) -> Value {
    let mut results: Vec<Value> = Vec::new();
    for val in vals {
        results.push(json_value(graph, val.read().clone()));
    }
    Value::Array(results)
}

/// JSON number for a Stof number.
/// JSON has no infinity or NaN, so those are the strings "Infinity", "-Infinity", and "NaN" (valid JSON that keeps
/// the value; JavaScript's Number() reads them, and JSON import reads them back as numbers).
fn num_value(value: Num) -> Value {
    match value {
        Num::Int(v) => Value::Number(Number::from(v)),
        Num::Float(v) |
        Num::Units(v, _) => match Number::from_f64(v) {
            Some(number) => Value::Number(number),
            None => Value::String(crate::runtime::float_text(v)),
        },
    }
}
