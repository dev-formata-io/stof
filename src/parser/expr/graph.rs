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
use nom::{branch::alt, bytes::complete::tag, character::complete::{char, multispace0}, combinator::{map, opt, recognize}, multi::{many0, separated_list1}, sequence::{delimited, preceded}, IResult, Parser};
use crate::{model::SId, parser::{statement::declare::{note_referenced, note_used}, doc::StofParseError, expr::expr, ident::{ident, ident_type}, whitespace::{paren_list, whitespace}}, runtime::{instruction::Instruction, instructions::{block::Block, empty::value_of, call::{FuncCall, NamedArg}, Base}}};


/// Graph interaction expression.
/// This is a variable lookup (symbol table or graph).
/// Or a function call.
/// Or an index operator (also a function call).
/// And is a chain of them all!
pub fn graph_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;

    // Is this a null checked expression?
    let (input, null_check) = opt(char('?')).parse(input)?;

    // Is this a reference?
    let (input, as_ref) = opt(char('&')).parse(input)?;

    // Get a variable or function call onto the stack, then optionally chain on more!
    let (mut input, first) = var_func(input, false, as_ref.is_some(), null_check.is_some())?;

    // Get the rest if any more!
    let rest;
    let additional;
    if null_check.is_some() {
        if as_ref.is_some() {
            (rest, additional) = many0(alt((
                preceded(alt((tag("."), tag("?."))), null_ref_chained_var_func),
                null_ref_chained_var_func
            ))).parse(input)?;
        } else {
            (rest, additional) = many0(alt((
                preceded(alt((tag("."), tag("?."))), null_chained_var_func),
                null_chained_var_func
            ))).parse(input)?;
        }
    } else {
        if as_ref.is_some() {
            (rest, additional) = many0(alt((
                preceded(tag("?."), null_ref_chained_var_func),
                preceded(char('.'), ref_chained_var_func),
                ref_chained_var_func
            ))).parse(input)?;
        } else {
            (rest, additional) = many0(alt((
                preceded(tag("?."), null_chained_var_func),
                preceded(char('.'), chained_var_func),
                chained_var_func
            ))).parse(input)?;
        }
    }
    input = rest;

    // If only one, then don't create a block...
    if additional.is_empty() {
        return Ok((input, first));
    }

    // Put em all together
    let mut block = Block::default();
    block.ins.push_back(first);
    for ins in additional { block.ins.push_back(ins); }
    Ok((input, Arc::new(block)))
}
/// What can follow a value to chain on it (Ex. after a parenthesized expression): `.field`, `.method(..)`,
/// `?.field` (null-safe), and `[index]`, any number of times.
pub fn value_chain(input: &str) -> IResult<&str, Vec<Arc<dyn Instruction>>, StofParseError> {
    many0(alt((
        preceded(tag("?."), null_chained_var_func),
        preceded(char('.'), chained_var_func),
        chained_index,
    ))).parse(input)
}
/// `[index]` chained on a value (and nothing else without a '.').
fn chained_index(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    if !input.starts_with('[') {
        return Err(nom::Err::Error(nom::error::ParseError::from_error_kind(input, nom::error::ErrorKind::Char)));
    }
    chained_var_func(input)
}
pub fn chained_var_func(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    var_func(input, true, false, false)
}
fn null_chained_var_func(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    var_func(input, true, false, true)
}
fn ref_chained_var_func(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    var_func(input, true, true, false)
}
fn null_ref_chained_var_func(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    var_func(input, true, true, true)
}
pub(self) fn var_func(input: &str, chained: bool, as_ref: bool, check_null: bool) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    // Special case of [idx][idx][idx] chaining
    if chained && input.starts_with('[') {
        let (input, idx) = index_expr(input)?;
        return Ok((input, Arc::new(FuncCall {
            as_ref,
            cnull: check_null,
            stack: chained,
            func: None,
            search: Some("get".into()), // indexing is `get` (a loop's `at` is by position)
            args: idx.into_iter().collect(),
            oself: None,
            site: Default::default(),
        })));
    }

    // Explicit library call: Lib::func(args). Always the library, never an object or variable.
    // Lib?::func(args) is null instead of an error when the library or function doesn't exist.
    if !chained {
        if let Ok((rest, (lib, null_safe, func))) = lib_path(input) {
            if let Ok((rest, args)) = call_expr(rest) {
                return Ok((rest, Arc::new(FuncCall {
                    as_ref,
                    cnull: check_null || null_safe,
                    stack: false,
                    func: None,
                    search: Some(format!("{lib}::{func}").into()),
                    args: args.into_iter().collect(),
                    oself: None,
                    site: Default::default(),
                })));
            }
        }
    }

    // Variable portion is not optional
    let start = input;
    let (input, path) = variable_expr(input)?;
    let mut path = path.to_string();

    // Optional call arguments portion is next
    let (mut input, mut call) = opt(call_expr).parse(input)?;

    // Optional index expr if call expr fails (Ex. "self.hello[5]" -> "self.hello.get(5)")
    if call.is_none() {
        let (inner, idx) = opt(index_expr).parse(input)?;
        if idx.is_some() {
            path.push_str(".get");
            input = inner;
            call = idx;
        }
    }

    // Bare names (not self/super/this) are checked against the function's variables after it's parsed
    if !chained {
        let first = path.split(['.', '?']).next().unwrap_or_default();
        if !first.is_empty() && !first.starts_with('<') && !KEYWORDS.contains(&first) {
            note_used(first); // for the variables an arrow function captures
            if !check_null {
                note_referenced(first, call.is_some() && !path.contains('.'), start);
            }
        }
    }

    // Return a call if there is a call, otherwise return a variable lookup.
    // A "?." anywhere in the call path (Ex. self.obj?.func()) makes the call null-safe: a missing object or
    // function is null instead of an error, like a leading "?".
    if let Some(args) = call {
        let null_safe = path.contains("?.");
        Ok((input, Arc::new(FuncCall {
            as_ref,
            cnull: check_null || null_safe,
            stack: chained,
            func: None,
            search: Some(path.into()),
            args: args.into_iter().collect(),
            oself: None,
            site: Default::default(),
        })))
    } else {
        path = path.replace('?', "");
        Ok((input, Arc::new(Base::LoadVariable(path.into(), chained, as_ref))))
    }
}


/// Words that are never variables (other parsers handle them; a failed alternative can still see them as names).
const KEYWORDS: [&str; 31] = ["self", "super", "this", "let", "const", "return", "if", "else", "while", "loop", "for", "in", "switch",
    "case", "default", "try", "catch", "break", "continue", "async", "await", "new", "typeof", "typename", "fn", "as", "null",
    "true", "false", "void", "on"];


/// Variable expression.
/// This is the optional first part of the graph interaction, and is a path into the graph or symbol table.
///
/// Ex. "a.my_func()" -> "a.my_func" would be the variable expr.
/// Ex. "myFunc()" -> "myFunc" would be the variable expr.
/// Ex. "self.child.func()" -> "self.child.func" would be the variable expr.
pub(self) fn variable_expr(input: &str) -> IResult<&str, &str, StofParseError> {
    recognize(separated_list1(alt((tag("."), tag("?."))), ident)).parse(input)
}


/// Library path of an explicit library call: (library, null-safe, function).
/// Ex. "Num::round(x, 2)" -> ("Num", false, "round"), "CloudWS?::send(..)" -> ("CloudWS", true, "send").
pub(self) fn lib_path(input: &str) -> IResult<&str, (&str, bool, &str), StofParseError> {
    let (input, lib) = ident_type(input)?;
    let (input, sep) = alt((tag("?::"), tag("::"))).parse(input)?;
    let (input, func) = ident_type(input)?;
    Ok((input, (lib, sep == "?::", func)))
}


/// Call expression.
/// This is what comes after the variable expression.
/// If this exists, the last section of the variable expr was actually a function name.
pub(super) fn call_expr(input: &str) -> IResult<&str, Vec<Arc<dyn Instruction>>, StofParseError> {
    paren_list(input, call_arg)
}
pub(self) fn call_arg(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;

    let (input, ins) = alt((
        named_arg,
        map(expr, value_of)
    )).parse(input)?;

    let (input, _) = whitespace(input)?;
    Ok((input, ins))
}
pub(self) fn named_arg(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, name) = ident(input)?;
    
    let (input, _) = multispace0(input)?;
    let (input, _) = char('=').parse(input)?;
    let (input, _) = multispace0(input)?;

    let (input, ins) = expr(input)?;
    Ok((input, Arc::new(NamedArg { name: SId::from(name), ins: value_of(ins) })))
}


/// Index expression.
/// Gets transformed into a "get(args)" call: by key for a map or object (its own `get` function, if it has one), by
/// position for a list, tuple, string, and the like.
pub(self) fn index_expr(input: &str) -> IResult<&str, Vec<Arc<dyn Instruction>>, StofParseError> {
    delimited(
        char('['),
        separated_list1(char(','), call_arg),
        char(']')
    ).parse(input)
}
