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
use rustc_hash::FxHashMap;
use serde_json::{Map, Value};
use crate::{model::{Field, Graph, NodeRef, SId, NOEXPORT_FIELD_ATTR}, runtime::{Val, Variable}};


/// Parse a serde_json Object value into a graph.
pub(crate) fn parse_json_object_value(graph: &mut Graph, node: &NodeRef, value: Value) {
    match value {
        Value::Object(map) => {
            for (field, val) in map {
                let jf = parse_json_field_value(graph, node, val, &field);
                graph.insert_stof_data(node, &field, Box::new(jf), None);
            }
        },
        _ => {
            let mut map = Map::new();
            map.insert("field".into(), value);
            parse_json_object_value(graph, node, Value::Object(map));
        }
    }
}

/// Parse a serde_json field value into the graph.
pub(crate) fn parse_json_field_value(graph: &mut Graph, node: &NodeRef, value: Value, field: &str) -> Field {
    match value {
        Value::Null => {
            Field::new(Variable::new(graph, true, Val::Null, false), None)
        },
        Value::Number(v)  => {
            let val: Val;
            if v.is_i64() {
                val = v.as_i64().unwrap().into();
            } else if v.is_u64() {
                val = v.as_u64().unwrap().into();
            } else if v.is_f64() {
                val = v.as_f64().unwrap().into();
            } else {
                val = Val::Null
            }
            Field::new(Variable::new(graph, true, val, false), None)
        },
        Value::String(v)  => {
            Field::new(Variable::new(graph, true, string_value(&v), false), None)
        },
        Value::Bool(v) => {
            Field::new(Variable::new(graph, true, Val::from(v), false), None)
        },
        Value::Array(vals) => {
            let mut jf_arr = Vector::default();
            parse_json_array_values(graph, node, vals, &mut jf_arr);
            Field::new(Variable::new(graph, true, Val::List(Box::new(jf_arr)), false), None)
        }
        Value::Object(_) => {
            // Parsing into an object that already has this object field: continue into it (merge)
            if let Some((child_node, attrs)) = Field::child_obj(graph, node, field) {
                parse_json_object_value(graph, &child_node, value);
                return Field::new(Variable::new(graph, true, Val::Obj(child_node), false), Some(attrs));
            }

            let child_node = graph.insert_node(field, Some(node.clone()), true);
            parse_json_object_value(graph, &child_node, value);

            let mut attrs = FxHashMap::default();
            attrs.insert(NOEXPORT_FIELD_ATTR.to_string(), Val::Null); // don't export object fields
            Field::new(Variable::new(graph, true, Val::Obj(child_node), false), Some(attrs))
        },
    }
}

/// Parse array values.
pub(crate) fn parse_json_array_values(graph: &mut Graph, node: &NodeRef, vals: Vec<Value>, res: &mut Vector<Item>) {
    for val in vals {
        match val {
            Value::Null => {
                res.push_back(Item::new(Val::Null));
            },
            Value::Number(v)  => {
                let val: Val;
                if v.is_i64() {
                    val = v.as_i64().unwrap().into();
                } else if v.is_u64() {
                    val = v.as_u64().unwrap().into();
                } else if v.is_f64() {
                    val = v.as_f64().unwrap().into();
                } else {
                    val = Val::Null
                }
                res.push_back(Item::new(val));
            },
            Value::String(v)  => {
                res.push_back(Item::new(string_value(&v)));
            },
            Value::Bool(v) => {
                res.push_back(Item::new(Val::from(v)));
            },
            Value::Array(vals) => {
                let mut jf_arr = Vector::default();
                parse_json_array_values(graph, node, vals, &mut jf_arr);
                res.push_back(Item::new(Val::List(Box::new(jf_arr))));
            }
            Value::Object(_) => {
                let id = SId::default();
                let child_node = graph.insert_node_id(&id, &id, Some(node.clone()), false);
                parse_json_object_value(graph, &child_node, val);
                res.push_back(Item::new(Val::Obj(child_node)));
            },
        }
    }
}


/// A JSON string as a value: "Infinity", "-Infinity", and "NaN" exactly are the numbers JSON can't write (how JSON
/// export writes them); any other string is a string.
fn string_value(text: &str) -> Val {
    match text {
        "Infinity" => Val::from(f64::INFINITY),
        "-Infinity" => Val::from(f64::NEG_INFINITY),
        "NaN" => Val::from(f64::NAN),
        _ => Val::from(text),
    }
}


/// A JSON value as a plain Stof value (objects as maps), as parsing it into an object and reading that object's
/// fields back as a map would give (see Std.from_json).
pub(crate) fn json_value_to_val(value: Value) -> Val {
    match value {
        Value::Null => Val::Null,
        Value::Bool(v) => Val::from(v),
        Value::Number(v) => {
            if let Some(int) = v.as_i64() { int.into() }
            else if let Some(int) = v.as_u64() { int.into() }
            else if let Some(float) = v.as_f64() { float.into() }
            else { Val::Null }
        },
        Value::String(v) => string_value(&v),
        Value::Array(vals) => Val::List(Box::new(vals.into_iter().map(|val| Item::new(json_value_to_val(val))).collect())),
        Value::Object(map) => Val::Map(map.into_iter().map(|(key, val)| (Item::new(Val::from(key.as_str())), Item::new(json_value_to_val(val)))).collect()),
    }
}
