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
use arcstr::ArcStr;
use imbl::{vector, Vector};
use nom::{bytes::complete::tag, branch::alt, character::complete::{char, multispace0}, combinator::{map, not, recognize}, multi::separated_list1, sequence::{delimited, preceded, terminated}, IResult, Parser};
use crate::{parser::statement::declare::{note_declared, note_assigned, note_used}, parser::{doc::StofParseError, expr::expr, ident::ident, whitespace::whitespace}, runtime::{instruction::Instruction, instructions::{assign::{CompoundAssignIns, CompoundTarget, SetFieldIns}, destructure::{DestructureAssignIns, Pattern}, block::Block, call::FuncCall, empty::{value_of, EmptyIns}, ops::Op, Base}}};


/// Assign statement.
pub fn assign(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, _) = whitespace(input)?;
    alt((
        assign_pattern,
        assign_variable,
        add_assign_variable,
        sub_assign_variable,
        mul_assign_variable,
        div_assign_variable,
        mod_assign_variable,
        band_assign_variable,
        bor_assign_variable,
        bxor_assign_variable,
        bshl_assign_variable,
        bshr_assign_variable
    )).parse(input)
}


/// Assign to a field of a computed object (Ex. `self.customer(id).type = x`, `list[0].name = 'a'`).
/// Called by the expression statement after it parsed `target` (so the left side is parsed once, no backtracking):
/// if `=` (not `==`) follows and the target ends in a field after a call or index, this is an assignment.
/// The object is evaluated first, then the value, then the field is set on that object (created if needed).
pub(crate) fn computed_target_assign<'a>(target: &Arc<dyn Instruction>, rest: &'a str) -> Option<IResult<&'a str, Vector<Arc<dyn Instruction>>, StofParseError>> {
    if let Some(assignment) = index_assign(target, rest) { return Some(assignment); }

    // Ex. [call self.customer(id), load chained "type"]: the object steps, then the field path
    let block = target.as_dyn_any().downcast_ref::<Block>()?;
    if block.ins.len() < 2 { return None; }
    let Some(Base::LoadVariable(path, true, false)) = block.ins.last().and_then(|ins| ins.as_dyn_any().downcast_ref::<Base>()) else {
        return None;
    };
    let path = path.clone();
    if let Some((rest, op)) = compound_op(rest) {
        // Ex. self.customer(id).count += 1: the object, then its field's value, `v`, and the op, then the field is set
        return Some((|| {
            let (rest, value) = expr(rest)?;
            let (rest, _) = preceded(multispace0, char(';')).parse(rest)?;
            let mut object = Block::default();
            object.ins = block.ins.clone();
            object.ins.pop_back();
            let mut instructions = Vector::default();
            instructions.push_back(Arc::new(object) as Arc<dyn Instruction>);
            instructions.push_back(Arc::new(CompoundAssignIns { target: CompoundTarget::Field(path), op, value: value_of(value) }) as Arc<dyn Instruction>);
            Ok((rest, instructions))
        })());
    }
    let parsed: IResult<&str, &str, StofParseError> = delimited(multispace0, recognize(terminated(char('='), not(char('=')))), multispace0).parse(rest);
    let Ok((rest, _)) = parsed else { return None };

    Some((|| {
        let (rest, value) = expr(rest)?;
        let (rest, _) = preceded(multispace0, char(';')).parse(rest)?;
        let mut object = Block::default();
        object.ins = block.ins.clone();
        object.ins.pop_back();

        let mut instructions = Vector::default();
        instructions.push_back(Arc::new(object) as Arc<dyn Instruction>);
        instructions.push_back(value_of(value));
        instructions.push_back(Arc::new(SetFieldIns { path }) as Arc<dyn Instruction>);
        Ok((rest, instructions))
    })())
}


/// Assign a variable statement.
/// `x[k] = v`: `x.set(k, v)`, as `x[k]` is `x.get(k)`, on a path (`l[1]` is `l.get(1)`) or on what's before it
/// (`f()[1]`, `l[2][0]`). An object's own `set` function, if it has one, else its library's (List.set, Map.set, Obj.set).
fn index_assign<'a>(target: &Arc<dyn Instruction>, rest: &'a str) -> Option<IResult<&'a str, Vector<Arc<dyn Instruction>>, StofParseError>> {
    let mut collection: Vector<Arc<dyn Instruction>> = Vector::default();
    let index_call = if let Some(call) = target.as_dyn_any().downcast_ref::<FuncCall>() {
        let path = call.search.as_deref()?.strip_suffix(".get")?;
        if call.stack || path.is_empty() { return None; }
        collection.push_back(Arc::new(Base::LoadVariable(path.into(), false, false)));
        call
    } else {
        let block = target.as_dyn_any().downcast_ref::<Block>()?;
        let call = block.ins.last()?.as_dyn_any().downcast_ref::<FuncCall>()?;
        if !call.stack || call.search.as_deref() != Some("get") { return None; }
        collection = block.ins.clone();
        collection.pop_back();
        call
    };
    if index_call.as_ref || index_call.cnull || index_call.args.len() != 1 { return None; }
    if let Some((rest, op)) = compound_op(rest) {
        // `x[k] op= v`: the collection and the key once, then `x.set(k, x.get(k) op v)`
        let index = index_call.args[0].clone();
        return Some((|| {
            let (rest, value) = expr(rest)?;
            let (rest, _) = preceded(multispace0, char(';')).parse(rest)?;
            let mut instructions = collection;
            instructions.push_back(value_of(index));
            instructions.push_back(Arc::new(CompoundAssignIns { target: CompoundTarget::Index, op, value: value_of(value) }));
            Ok((rest, instructions))
        })());
    }
    let parsed: IResult<&str, &str, StofParseError> = delimited(multispace0, recognize(terminated(char('='), not(char('=')))), multispace0).parse(rest);
    let Ok((rest, _)) = parsed else { return None };
    let index = index_call.args[0].clone();
    Some((|| {
        let (rest, value) = expr(rest)?;
        let (rest, _) = preceded(multispace0, char(';')).parse(rest)?;
        let mut call = Block::default();
        call.ins = collection;
        call.ins.push_back(Arc::new(FuncCall {
            func: None,
            search: Some("set".into()),
            stack: true,
            as_ref: false,
            cnull: false,
            args: vector![value_of(index), value_of(value)],
            oself: None,
            site: Default::default(),
        }));
        // what `set` returns isn't kept
        Ok((rest, vector![Arc::new(EmptyIns { ins: Arc::new(call) }) as Arc<dyn Instruction>]))
    })())
}


/// Destructuring assignment: `[a, b] = [b, a];`, `(key, value) = pair;`, `[self.first, _] = list;`. Items by position,
/// into variables or fields that exist (a nested `[..]` or `(..)` takes an item apart too). The whole value is taken
/// first, so `[a, b] = [b, a]` swaps.
pub(self) fn assign_pattern(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, pattern) = preceded(multispace0, |i| items_pattern(i, 0)).parse(input)?;
    let (input, _) = delimited(multispace0, terminated(char('='), not(char('='))), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;
    Ok((input, vector![value_of(expr), Arc::new(DestructureAssignIns { pattern }) as Arc<dyn Instruction>]))
}

/// `[target, ..]` or `(target, ..)`, where a target is a name or path (`_` skips an item) or another of these. Fails
/// without committing, so an expression statement that starts with `[` or `(` still parses as one. Nested patterns go
/// a few levels deep at most (deeper input is an expression: Ex. `((((x))))`, which the expression parser limits).
fn items_pattern(input: &str, depth: usize) -> IResult<&str, Pattern, StofParseError> {
    if depth > 8 { return Err(nom::Err::Error(StofParseError::from("a pattern nested too deeply"))); }
    let (mut input, open) = alt((char('['), char('('))).parse(input)?;
    let close = if open == '[' { ']' } else { ')' };
    let mut items = Vec::new();
    loop {
        let (rest, _) = multispace0(input)?;
        if items.len() > 0 || !rest.starts_with(close) {
            let (rest, target) = alt((|i| items_pattern(i, depth + 1), map(recognize(separated_list1(char('.'), ident)), |name: &str| {
                if name != "_" {
                    let first = name.split('.').next().unwrap_or_default();
                    note_assigned(first);
                    note_used(first);
                }
                Pattern::Name(name.into())
            }))).parse(rest)?;
            items.push((target, None));
            let (rest, _) = multispace0(rest)?;
            if let Some(rest) = rest.strip_prefix(',') { input = rest; continue; }
            let (rest, _) = char(close)(rest)?;
            input = rest;
            break;
        }
        let (rest, _) = char(close)(rest)?;
        input = rest;
        break;
    }
    if items.is_empty() { return Err(nom::Err::Error(StofParseError::from("an empty pattern assigns nothing"))); }
    Ok((input, Pattern::Items(items)))
}


/// A compound assignment's operator (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`), and what follows it.
fn compound_op(input: &str) -> Option<(&str, Op)> {
    let parsed: IResult<&str, &str, StofParseError> = preceded(multispace0, alt((
        tag("+="), tag("-="), tag("*="), tag("/="), tag("%="), tag("&="), tag("|="), tag("^="), tag("<<="), tag(">>="),
    ))).parse(input);
    let (rest, op) = parsed.ok()?;
    let op = match op {
        "+=" => Op::Add, "-=" => Op::Sub, "*=" => Op::Mul, "/=" => Op::Div, "%=" => Op::Mod,
        "&=" => Op::BAND, "|=" => Op::BOR, "^=" => Op::BXOR, "<<=" => Op::BSHL, _ => Op::BSHR,
    };
    let (rest, _) = multispace0::<&str, StofParseError>(rest).ok()?;
    Some((rest, op))
}


pub(self) fn assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(char('='), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;
    // Ex. "Name = new root {}" or "Storage.graph = map()" creates the root if needed (so the name exists,
    // in this function and in others)
    let first = varname.split('.').next().unwrap_or_default();
    note_declared(first);
    note_assigned(first);
    note_used(first);

    let mut block = Vector::default();
    block.push_back(value_of(expr));
    block.push_back(Arc::new(Base::SetVariable(varname.to_string().into())));
    Ok((input, block))
}


/// Add assign a variable statement. "+="
pub(self) fn add_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("+="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::Add)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Sub assign a variable statement. "-="
pub(self) fn sub_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("-="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::Sub)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Multiply assign a variable statement. "*="
pub(self) fn mul_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("*="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::Mul)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Divide assign a variable statement. "/="
pub(self) fn div_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("/="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::Div)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Mod assign a variable statement. "%="
pub(self) fn mod_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("%="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::Mod)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Bit and assign a variable statement. "&="
pub(self) fn band_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("&="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::BAND)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Bit or assign a variable statement. "|="
pub(self) fn bor_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("|="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::BOR)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Bit xor assign a variable statement. "^="
pub(self) fn bxor_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("^="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::BXOR)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Bit shift left assign a variable statement. "<<="
pub(self) fn bshl_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag("<<="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::BSHL)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}


/// Bit shift right assign a variable statement. ">>="
pub(self) fn bshr_assign_variable(input: &str) -> IResult<&str, Vector<Arc<dyn Instruction>>, StofParseError> {
    let (input, varname) = delimited(multispace0, recognize(separated_list1(char('.'), ident)), multispace0).parse(input)?;
    let (input, _) = terminated(tag(">>="), multispace0).parse(input)?;
    let (input, expr) = expr(input)?;

    let mut block = Vector::default();
    let varname: ArcStr = varname.to_string().into();
    note_used(varname.split('.').next().unwrap_or_default());

    // left to right: the variable, then the value, op, then set
    block.push_back(Arc::new(Base::LoadVariable(varname.clone(), false, false)) as Arc<dyn Instruction>);
    block.push_back(expr);
    block.push_back(Arc::new(Base::AssignOp(Op::BSHR)));
    block.push_back(Arc::new(Base::SetVariable(varname)));
    Ok((input, block))
}

