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

use std::sync::Arc;
use imbl::vector;
use nom::{branch::alt, bytes::complete::tag, character::complete::multispace0, combinator::{map, opt}, sequence::{delimited, preceded, terminated}, IResult, Parser};
use rustc_hash::FxHashMap;
use crate::{parser::statement::declare::{end_scope, note_declared, scope_start, used_names_len, used_names_since}, model::{DataRef, Func, ARROW_FUNC_ATTR, ASYNC_FUNC_ATTR}, parser::{source, doc::StofParseError, expr::expr, func::{any_parameter, return_keyword}, statement::block, types::parse_type, whitespace::{paren_list, whitespace}}, runtime::{instruction::{Instruction, Instructions}, instructions::func::FuncLit, Type, Val}};


/// Arrow function "literal" value.
pub fn func_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;
    let start = input;
    let (input, async_fn) = opt(terminated(tag("async"), multispace0)).parse(input)?;
    let (input, params) = paren_list(input, any_parameter)?;
    let scope = scope_start();
    for param in &params { note_declared(param.name.as_ref()); } // visible to the arrow body
    let (input, return_type) = opt(preceded(delimited(multispace0, alt((tag(":"), tag("->"))), multispace0), parse_type)).parse(input)?;
    let (input, _) = delimited(multispace0, tag("=>"), multispace0).parse(input)?;
    let used_start = used_names_len();
    let (input, instructions) = alt((
        block,
        map(preceded(return_keyword, expr), |ins| vector![ins]) // an optional `return` (Ex. `(x) => return x * 2`)
    )).parse(input)?;
    end_scope(scope);

    let mut rtype = Type::Void;
    if let Some(ty) = return_type {
        rtype = ty;
    }
    
    let mut attrs = FxHashMap::default();
    attrs.insert(ARROW_FUNC_ATTR.to_string(), Val::Null); // sees the variables where it's called (closure-like)
    if async_fn.is_some() {
        attrs.insert(ASYNC_FUNC_ATTR.to_string(), Val::Null); // this is an async arrow function
    }

    // the outer variables the body uses (its own parameters aren't captured)
    let capture_names = used_names_since(used_start).map(|mut names| {
        names.retain(|name| !params.iter().any(|param| param.name.as_ref() == name.as_str()));
        Arc::new(names)
    });

    let dref = DataRef::default();
    let mut arrow_func = Func::new(params.into_iter().collect(), rtype, Instructions::from(instructions), Some(attrs));
    arrow_func.src = source::locate(start);
    if source::keep_source_enabled() { arrow_func.source = Some(start[..start.len() - input.len()].into()); }
    arrow_func.capture_names = capture_names;
    Ok((input, Arc::new(FuncLit { dref, func: arrow_func }) as Arc<dyn Instruction>))
}
