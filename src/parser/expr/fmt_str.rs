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
use nom::{branch::alt, bytes::complete::{tag, take_until}, character::complete::char, combinator::{map, opt}, error::ParseError, multi::{fold_many0, separated_list1}, sequence::{delimited, preceded}, IResult, Parser};
use crate::{model::libraries::stof_std::StdIns, parser::{doc::StofParseError, expr::{expr, graph::chained_var_func}, string::{triple_string, unknown_escape}, whitespace::whitespace}, runtime::{instruction::Instruction, instructions::{block::Block, Base, BINARY_ADD}, Val}};


/// Formatted string expression.
/// Ex: `This is a cool ${value + other}!`
/// Always a str: each ${expr} is printed like str(expr), then the parts are joined.
pub fn formatted_string_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;
    let start = input;
    let (input, inner) = inner_formatted(input)?;

    match parse_inner(&inner) {
        Ok((_, expr)) => {
            // Optional chained calls, like any other literal (Ex. `${name}`.upper())
            let (input, additional) = opt(preceded(char('.'), separated_list1(char('.'), chained_var_func))).parse(input)?;
            let Some(additional) = additional else { return Ok((input, expr)); };
            let mut block = Block::default();
            block.ins.push_back(expr);
            for ins in additional { block.ins.push_back(ins); }
            Ok((input, Arc::new(block) as Arc<dyn Instruction>))
        },
        Err(error) => {
            // the inner parse is on a copy: report the error at the template string
            Err(error.map(|mut error| {
                error.pos = Some(start.as_ptr() as usize);
                if error.message.is_empty() { error.message = "invalid expression in template string".into(); }
                error
            }))
        }
    }
}


/// Triple quoted string expression: raw text, with its indentation removed (see parser::string::triple_string), and
/// `${expr}` parts printed into it like a template string. `\${` is a literal `${`; other backslashes are text.
/// Ex: """
///         Summarize ${name}'s usage.
///         """
pub fn triple_string_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;
    let start = input;
    let (input, text) = triple_string(input)?;
    let text = text.replace("\\$", ESCAPED_DOLLAR_STR);

    match parse_inner(&text) {
        Ok((_, expr)) => {
            let (input, additional) = opt(preceded(char('.'), separated_list1(char('.'), chained_var_func))).parse(input)?;
            let Some(additional) = additional else { return Ok((input, expr)); };
            let mut block = Block::default();
            block.ins.push_back(expr);
            for ins in additional { block.ins.push_back(ins); }
            Ok((input, Arc::new(block) as Arc<dyn Instruction>))
        },
        Err(error) => {
            Err(error.map(|mut error| {
                error.pos = Some(start.as_ptr() as usize);
                if error.message.is_empty() { error.message = "invalid expression in \"\"\" string".into(); }
                error
            }))
        }
    }
}


/// Stand-in for an escaped "\$" while the template is split into literals and ${expr} parts, so "\${" is
/// never read as an expression. Literal parts turn it back into "$".
const ESCAPED_DOLLAR: char = '\u{E000}';
const ESCAPED_DOLLAR_STR: &str = "\u{E000}";

fn literal(text: &str) -> Arc<dyn Instruction> {
    Arc::new(Base::Literal(Val::Str(text.replace(ESCAPED_DOLLAR, "$").into())))
}


/// Inner formatted string (to run additional parser on after)
fn inner_formatted(input: &str) -> IResult<&str, String, StofParseError> {
    let (rest, _) = char('`').parse(input)?;
    let mut out = String::new();
    let mut at = 0;
    let bytes = rest.as_bytes();
    while at < rest.len() {
        let c = rest[at..].chars().next().unwrap();
        match c {
            '`' => return Ok((&rest[at + 1..], out)),
            '\\' => {
                // escapes apply to the text, not to the expressions in it
                let next = &rest[at + 1..];
                let Some(e) = next.chars().next() else { break; };
                match e {
                    '\\' => out.push('\\'),
                    '`' => out.push('`'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '$' => out.push(ESCAPED_DOLLAR),
                    _ => { unknown_escape(next)?; }
                }
                at += 1 + e.len_utf8();
            },
            '$' if bytes.get(at + 1) == Some(&b'{') => {
                // an expression: copied as it's written (its own strings, braces, and template strings included)
                let end = expression_end(&rest[at + 2..]).ok_or_else(|| nom::Err::Error(StofParseError::from_error_kind(&rest[at..], nom::error::ErrorKind::Char)))?;
                out.push_str(&rest[at..at + 2 + end + 1]);
                at += 2 + end + 1;
            },
            _ => {
                out.push(c);
                at += c.len_utf8();
            },
        }
    }
    Err(nom::Err::Error(StofParseError::from_error_kind(input, nom::error::ErrorKind::Char)))
}


/// Where the `}` that closes an expression in a template string is (the byte index in `input`, which starts just after
/// its `${`), skipping braces and quotes in strings and nested template strings; None when it isn't closed.
fn expression_end(input: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut chars = input.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' => depth += 1,
            '}' => {
                if depth == 0 { return Some(i); }
                depth -= 1;
            },
            '\'' | '"' => {
                // a string: to its closing quote, past escapes
                loop {
                    match chars.next() {
                        None => return None,
                        Some((_, '\\')) => { chars.next(); },
                        Some((_, q)) if q == c => break,
                        _ => {},
                    }
                }
            },
            '`' => {
                // a template string in the expression: parsed the same way, to its end
                let (rest, _) = inner_formatted(&input[i..]).ok()?;
                let skip = input.len() - rest.len();
                while let Some((j, _)) = chars.clone().next() {
                    if j >= skip { break; }
                    chars.next();
                }
            },
            _ => {},
        }
    }
    None
}


fn parse_inner(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut res) = fold_many0(alt((
            parse_inner_expr,
            map(take_until("${"), |lit: &str| literal(lit))
        )),
        Vec::new,
        |mut instructions, ins| {
            instructions.push(ins);
            instructions
        }).parse(input)?;
    
    if !input.is_empty() {
        res.push(literal(input));
    }
    
    if res.is_empty() { return Ok((input, Arc::new(Base::Literal(Val::Str("".into()))))); }
    else if res.len() == 1 { return Ok((input, res.pop().unwrap())); }
    else {
        // parts run left to right, each joined to the text so far
        let mut block = Block::default();
        let mut parts = res.into_iter();
        if let Some(first) = parts.next() { block.ins.push_back(first); }
        for part in parts {
            block.ins.push_back(part);
            block.ins.push_back(BINARY_ADD.clone());
        }

        Ok((input, Arc::new(block)))
    }
}


/// Parse inner expr.
/// The value is printed to a str (like str(expr)), so the result never depends on the value types
/// (Ex. `${1}${2}` is "12", not 3; `${list}` is "[1, 2]", not a list).
fn parse_inner_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, inner) = delimited(tag("${"), expr, tag("}")).parse(input)?;
    let mut block = Block::default();
    block.ins.push_back(inner);
    block.ins.push_back(Arc::new(StdIns::String(1)));
    Ok((input, Arc::new(block)))
}
