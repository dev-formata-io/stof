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
use arcstr::{literal, ArcStr};
use imbl::{vector, Vector};
use nom::{branch::alt, bytes::complete::tag, character::complete::{char, multispace0}, combinator::{map, opt}, sequence::{delimited, preceded, terminated}, IResult, Parser};
use crate::parser::ident::keyword;
use crate::{parser::statement::declare::{note_declared, note_loop_names, pattern}, runtime::instructions::destructure::{DestructureIns, Pattern}, model::stof_std::COPY, parser::{doc::StofParseError, expr::expr, ident::ident, statement::{noscope_block, statement}, types::parse_type, whitespace::whitespace}, runtime::{instruction::{Instruction, Instructions}, instructions::{block::Block, call::FuncCall, forin::{ForInItem, ForInStep}, nullcheck::NullcheckIns, ops::{Op, OpIns}, whiles::WhileIns, Base}, Num, NumT, Type, Val}};


/// For in loop.
/// for (const x: int in thing) {}
/// for (const (key, value) in map) {} (destructuring, see `declare::pattern`)
pub fn for_in_loop(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, _) = whitespace(input)?;
    let start = input;

    let (input, loop_tag) = opt(terminated(preceded(char('^'), ident), multispace0)).parse(input)?;
    let (input, inner) = preceded(terminated(keyword("for"), multispace0), delimited(char('('), inner_loop, char(')'))).parse(input)?;
    note_loop_names(start.as_ptr() as usize);
    note_declared(inner.varname.as_str());
    let (input, ins) = alt((
        noscope_block,
        statement
    )).parse(input)?;

    // Declare iterable (has "at" and a "len" functions)
    // Declare length (stopping condition)
    // Declare index variable
    // Declare first & last variables
    let mut declare_instructions = Instructions::default();
    let length_var = literal!("length");
    let index_var = literal!("index");
    let first_var = literal!("first");
    let last_var = literal!("last");
    {
        declare_instructions.push(inner.expr);
        declare_instructions.push(Arc::new(Base::DeclareConstVar(literal!("iterable"), Arc::new(Type::Void))));
        
        declare_instructions.push(Arc::new(NullcheckIns::new(
            Arc::new(FuncCall { func: None, search: Some(literal!("iterable.len")), stack: false, args: vector![], as_ref: false, cnull: true, oself: None, site: Default::default() }),
            Arc::new(Base::Literal(Val::Num(Num::Int(0)))),
        )));
        declare_instructions.push(COPY.clone()); // make sure the length is not a reference
        declare_instructions.push(Arc::new(Base::DeclareConstVar(length_var.clone(), Arc::new(Type::Void))));

        declare_instructions.push(Arc::new(Base::Literal(Val::Num(Num::Int(0)))));
        declare_instructions.push(Arc::new(Base::DeclareVar(index_var.clone(), Arc::new(Type::Num(NumT::Int)))));

        declare_instructions.push(Arc::new(Base::Literal(Val::Bool(true))));
        declare_instructions.push(Arc::new(Base::DeclareVar(first_var.clone(), Arc::new(Type::Bool))));
        // a single item is the first and the last
        declare_instructions.push(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(length_var.clone(), false, false)),
            op: Op::Eq,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
        }));
        declare_instructions.push(Arc::new(Base::DeclareVar(last_var.clone(), Arc::new(Type::Bool))));
    }

    // Test instruction
    // index < length
    let test: Arc<dyn Instruction> = Arc::new(OpIns {
        lhs: Arc::new(Base::LoadVariable(index_var.clone(), false, false)),
        op: Op::Less,
        rhs: Arc::new(Base::LoadVariable(length_var.clone(), false, false))
    });

    // Increment instructions
    // index += 1
    // first = false
    // last = index == length - 1
    let mut inc_instructions = Instructions::default();
    {
        inc_instructions.push(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(index_var.clone(), false, false)),
            op: Op::Add,
            rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
        }));
        inc_instructions.push(Arc::new(Base::SetVariable(index_var.clone())));
        
        inc_instructions.push(Arc::new(Base::Literal(Val::Bool(false))));
        inc_instructions.push(Arc::new(Base::SetVariable(first_var)));
        inc_instructions.push(Arc::new(OpIns {
            lhs: Arc::new(Base::LoadVariable(index_var.clone(), false, false)),
            op: Op::Eq,
            rhs: Arc::new(OpIns {
                lhs: Arc::new(Base::LoadVariable(length_var, false, false)),
                op: Op::Sub,
                rhs: Arc::new(Base::Literal(Val::Num(Num::Int(1)))),
            }),
        }));
        inc_instructions.push(Arc::new(Base::SetVariable(last_var)));
    }


    // Inner instructions (declare the variable each time)
    let mut inner_instructions = Instructions::default();
    let mut vartype = Type::Void;
    if let Some(vt) = inner.typed { vartype = vt; }

    let item_call: Arc<dyn Instruction> = Arc::new(FuncCall {
        func: None,
        search: Some(literal!("iterable.at")),
        stack: false,
        args: vector![Arc::new(Base::LoadVariable(index_var, false, false)) as Arc<dyn Instruction>],
        as_ref: inner.as_ref,
        cnull: true,
        oself: None,
        site: Default::default(),
    });
    inner_instructions.push(Arc::new(ForInItem { fallback: item_call, as_ref: inner.as_ref })); // the call, natively for a value

    if !vartype.empty() { // cast to the right type
        inner_instructions.push(Arc::new(Base::Cast(vartype.clone())));
    }
    if let Some(pattern) = inner.pattern {
        inner_instructions.push(Arc::new(DestructureIns { pattern, is_const: inner.is_const }));
    } else if inner.is_const {
        inner_instructions.push(Arc::new(Base::DeclareConstVar(inner.varname, Arc::new(vartype))));
    } else {
        inner_instructions.push(Arc::new(Base::DeclareVar(inner.varname, Arc::new(vartype))));
    }

    inner_instructions.append(&ins);

    let mut tag = None;
    if let Some(ltag) = loop_tag {
        tag = Some(ArcStr::from(ltag));
    }

    let while_ins: Arc<dyn Instruction> = Arc::new(WhileIns {
        tag,
        test,
        ins: inner_instructions.instructions.into_iter().collect(),
        declare: Some(Arc::new(Block { ins: declare_instructions.instructions.into_iter().collect() })),
        inc: Some(Arc::new(ForInStep { fallback: Arc::new(Block { ins: inc_instructions.instructions.into_iter().collect() }) })),
        expanded: Default::default(),
    });
    Ok((input, vector![while_ins]))
}

/// Inner info.
fn inner_loop(input: &str) -> IResult<&str, LoopInner, StofParseError> {
    alt((const_var_in, var_in)).parse(input)
}

struct LoopInner {
    pub varname: ArcStr,
    pub pattern: Option<Pattern>, // destructuring instead of a variable
    pub is_const: bool,
    pub typed: Option<Type>,
    pub expr: Arc<dyn Instruction>,
    pub as_ref: bool,
}

/// Const var in.
fn const_var_in(input: &str) -> IResult<&str, LoopInner, StofParseError> {
    let (input, _) = multispace0(input)?;
    let (input, (varname, pattern)) = preceded(tag("const"), preceded(multispace0, name_or_pattern)).parse(input)?;
    let (input, typed) = opt(preceded(multispace0, preceded(char(':'), parse_type))).parse(input)?;
    let (input, _) = delimited(multispace0, tag("in"), multispace0).parse(input)?;
    let (input, as_ref) = opt(terminated(char('&'), multispace0)).parse(input)?;
    let (input, expr) = expr(input)?;
    Ok((input, LoopInner { varname: varname.into(), pattern, is_const: true, typed, expr, as_ref: as_ref.is_some() }))
}

/// Loop variable name, or a destructuring pattern (its variables are declared by the pattern).
fn name_or_pattern(input: &str) -> IResult<&str, (&str, Option<Pattern>), StofParseError> {
    alt((
        map(ident, |name| (name, None)),
        map(pattern, |pattern| ("", Some(pattern))),
    )).parse(input)
}

/// Var in.
fn var_in(input: &str) -> IResult<&str, LoopInner, StofParseError> {
    let (input, _) = multispace0(input)?;
    let (input, (varname, pattern)) = preceded(tag("let"), preceded(multispace0, name_or_pattern)).parse(input)?;
    let (input, typed) = opt(preceded(multispace0, preceded(char(':'), parse_type))).parse(input)?;
    let (input, _) = delimited(multispace0, tag("in"), multispace0).parse(input)?;
    let (input, as_ref) = opt(terminated(char('&'), multispace0)).parse(input)?;
    let (input, expr) = expr(input)?;
    Ok((input, LoopInner { varname: varname.into(), pattern, is_const: false, typed, expr, as_ref: as_ref.is_some() }))
}
