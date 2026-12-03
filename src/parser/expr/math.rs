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
use nom::{IResult, Parser, branch::alt, bytes::complete::tag, character::complete::{char, space0}, combinator::{map, not}, multi::{many0, many0_count}, sequence::{pair, preceded, terminated}};
use crate::{parser::{doc::StofParseError, expr::{async_expr, await_expr, block_expr, fmt_str::{formatted_string_expr, triple_string_expr}, graph::graph_expr, list_expr, literal::literal_expr, map_expr, set_expr, switch_expr, paren_expr, typename_expr, typeof_expr}, whitespace::whitespace}, runtime::{instruction::Instruction, instructions::{block::Block, call::FuncCall, empty::value_of, step::{StepIns, StepTarget}, ops::{Op, OpIns}, Base, NOOP, NOT_TRUTHY, TRUTHY}, Num, Val}};


/// Parse a math expr.
/// Logical ops are evaluated last (&&, ||) left to right.
/// Then comparison ops (==, !=, <=, >=, >, <) left to right.
/// Then addition and subtraction (+, -) left to right.
/// Then multiplication, etc. (*, /, %) left to right.
/// Then bitwise operations (|, &, ^, <<, >>) left to right.
/// Then the prefixes on a primary expr (-, !).
pub fn math_expr(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = whitespace(input)?;
    logical(input)
}

/// Logical and and or (the highest level).
pub(self) fn logical(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut lhs) = compare(input)?;
    let (input, ops) = many0(
        alt((
            map(preceded(pair(tag("&&"), whitespace), compare), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::And, rhs: value_of(ins) }
            }),
            map(preceded(pair(tag("||"), whitespace), compare), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Or, rhs: value_of(ins) }
            })
        ))
    ).parse(input)?;
    for mut op in ops {
        op.lhs = value_of(lhs);
        lhs = Arc::new(op) as Arc<dyn Instruction>;
    }
    Ok((input, lhs))
}

/// Comparison operations.
pub(self) fn compare(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut lhs) = add_sub(input)?;
    let (input, ops) = many0(
        alt((
            map(preceded(pair(tag("=="), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Eq, rhs: value_of(ins) }
            }),
            map(preceded(pair(tag("!="), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Neq, rhs: value_of(ins) }
            }),
            map(preceded(pair(tag(">="), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::GreaterOrEq, rhs: value_of(ins) }
            }),
            map(preceded(pair(tag("<="), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::LessOrEq, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('>'), not(tag(">="))), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Greater, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('<'), not(tag("<="))), whitespace), add_sub), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Less, rhs: value_of(ins) }
            })
        ))
    ).parse(input)?;
    for mut op in ops {
        op.lhs = value_of(lhs);
        lhs = Arc::new(op) as Arc<dyn Instruction>;
    }
    Ok((input, lhs))
}

/// Add subtract.
pub(self) fn add_sub(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut lhs) = mul_div(input)?;
    let (input, ops) = many0(
        alt((
            map(preceded(pair(terminated(char('-'), not(char('='))), whitespace), mul_div), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Sub, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('+'), not(char('='))), whitespace), mul_div), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Add, rhs: value_of(ins) }
            })
        ))
    ).parse(input)?;
    for mut op in ops {
        op.lhs = value_of(lhs);
        lhs = Arc::new(op) as Arc<dyn Instruction>;
    }
    Ok((input, lhs))
}

/// Multiply, divide, or mod.
pub(self) fn mul_div(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut lhs) = bitwise(input)?;
    let (input, ops) = many0(
        alt((
            map(preceded(pair(terminated(char('*'), not(char('='))), whitespace), bitwise), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Mul, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('/'), not(char('='))), whitespace), bitwise), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Div, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('%'), not(char('='))), whitespace), bitwise), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::Mod, rhs: value_of(ins) }
            })
        ))
    ).parse(input)?;
    for mut op in ops {
        op.lhs = value_of(lhs);
        lhs = Arc::new(op) as Arc<dyn Instruction>;
    }
    Ok((input, lhs))
}

/// Bit and, or, xor, bshl, or bshr.
pub(self) fn bitwise(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, mut lhs) = primary(input)?;
    let (input, ops) = many0(
        alt((
            map(preceded(pair(terminated(char('&'), not(char('='))), whitespace), primary), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::BAND, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('|'), not(char('='))), whitespace), primary), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::BOR, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(char('^'), not(char('='))), whitespace), primary), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::BXOR, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(tag("<<"), not(char('='))), whitespace), primary), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::BSHL, rhs: value_of(ins) }
            }),
            map(preceded(pair(terminated(tag(">>"), not(char('='))), whitespace), primary), |ins| {
                OpIns { lhs: NOOP.clone(), op: Op::BSHR, rhs: value_of(ins) }
            })
        ))
    ).parse(input)?;
    for mut op in ops {
        op.lhs = value_of(lhs);
        lhs = Arc::new(op) as Arc<dyn Instruction>;
    }
    Ok((input, lhs))
}

/// Primary element in a math expr (an atom with optional "!" or "-" prefixes).
/// Also the operand of the unary "typeof" and "typename" operators.
pub(crate) fn primary(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    let (input, _) = space0(input)?;

    let (input, not_count) = many0_count(char('!')).parse(input)?;
    if not_count > 0 {
        let (input, ins) = operand.parse(input)?;
        
        let mut block = Block::default();
        block.ins.push_back(ins);
        
        if not_count % 2 == 0 {
            block.ins.push_back(TRUTHY.clone());
        } else {
            block.ins.push_back(NOT_TRUTHY.clone());
        }

        let (input, _) = space0(input)?;
        return Ok((input, Arc::new(block)));
    }

    let (input, ins) = alt((
        operand,
        map(preceded(char('-'), operand), |ins| {
            Arc::new(OpIns { lhs: Arc::new(Base::Literal(Val::Num(Num::Int(-1)))), op: Op::Mul, rhs: value_of(ins) }) as Arc<dyn Instruction>
        })
    )).parse(input)?;
    let (input, _) = space0(input)?;
    Ok((input, ins))
}

/// An atom, or an increment or decrement of one: `x++`, `x--` (the value before), `++x`, `--x` (the value after).
/// The operator is next to the variable, field, or item it changes. `--5` is still `-(-5)`.
fn operand(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    for (op, inc) in [("++", true), ("--", false)] {
        if let Some(rest) = input.strip_prefix(op) {
            if let Ok((rest, target)) = atom(rest) {
                if let Some(step) = step_of(&target, inc, false) { return Ok((rest, step)); }
            }
            if inc { return Err(nom::Err::Failure(StofParseError::from("'++' changes a variable, field, or item"))); }
        }
    }
    let (rest, target) = atom(input)?;
    for (op, inc) in [("++", true), ("--", false)] {
        if let Some(after) = rest.strip_prefix(op) {
            if let Some(step) = step_of(&target, inc, true) { return Ok((after, step)); }
            if inc { return Err(nom::Err::Failure(StofParseError::from("'++' changes a variable, field, or item"))); }
        }
    }
    Ok((rest, target))
}

/// The increment or decrement of what `target` loads, if it's a place that can be set (see place_of).
fn step_of(target: &Arc<dyn Instruction>, inc: bool, post: bool) -> Option<Arc<dyn Instruction>> {
    let (mut block, target) = place_of(target)?;
    block.ins.push_back(Arc::new(StepIns { target, inc, post }));
    Some(if block.ins.len() == 1 { block.ins.pop_back()? } else { Arc::new(block) })
}

/// The place `target` loads from, if it can be set: a variable or field by path (`x`, `self.count`), an item (`l[i]`,
/// `f()[0]`), or a field of a computed object (`self.customer(id).count`). The block puts what the place needs on the
/// stack (the collection and key, or the object), evaluated once.
pub(crate) fn place_of(target: &Arc<dyn Instruction>) -> Option<(Block, StepTarget)> {
    let any = target.as_dyn_any();
    let mut block = Block::default();
    if let Some(Base::LoadVariable(path, false, false)) = any.downcast_ref::<Base>() {
        return Some((block, StepTarget::Variable(path.clone())));
    }
    let index = |call: &FuncCall| (!call.as_ref && !call.cnull && call.args.len() == 1).then(|| call.args[0].clone());
    if let Some(call) = any.downcast_ref::<FuncCall>() {
        // `l[i]` is `l.get(i)`
        let path = call.search.as_deref()?.strip_suffix(".get")?;
        if call.stack || path.is_empty() { return None; }
        block.ins.push_back(Arc::new(Base::LoadVariable(path.into(), false, false)));
        block.ins.push_back(value_of(index(call)?));
        return Some((block, StepTarget::Index));
    }
    let steps = any.downcast_ref::<Block>()?;
    if steps.ins.len() < 2 { return None; }
    block.ins = steps.ins.clone();
    let last = block.ins.pop_back()?;
    let last = last.as_dyn_any();
    if let Some(call) = last.downcast_ref::<FuncCall>() {
        // `f()[i]`, `l[0][1]`: what's before, then `.get(i)`
        if !call.stack || call.search.as_deref() != Some("get") { return None; }
        block.ins.push_back(value_of(index(call)?));
        return Some((block, StepTarget::Index));
    }
    if let Some(Base::LoadVariable(path, true, false)) = last.downcast_ref::<Base>() {
        // `self.customer(id).count`: the object, then the field
        return Some((block, StepTarget::Field(path.clone())));
    }
    None
}

/// Smallest instruction in a math expr.
fn atom(input: &str) -> IResult<&str, Arc<dyn Instruction>, StofParseError> {
    alt([
        await_expr,
        async_expr,
        typename_expr,
        typeof_expr,
        paren_expr,
        list_expr,
        set_expr,
        map_expr,
        block_expr,
        switch_expr,
        triple_string_expr, // before literal_expr, whose "" would read `"""` as an empty string
        literal_expr,
        formatted_string_expr,
        graph_expr,
    ]).parse(input)
}


#[cfg(test)]
mod tests {
    use crate::{model::Graph, parser::expr::math::math_expr, runtime::Runtime};

    #[test]
    fn add() {
        let (_input, res) = math_expr("6 + 3").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 9.into());
    }

    #[test]
    fn sub() {
        let (_input, res) = math_expr("6 - 3").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 3.into());
    }

    #[test]
    fn mul() {
        let (_input, res) = math_expr("6 * 3").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 18.into());
    }

    #[test]
    fn div() {
        let (_input, res) = math_expr("6 / 3").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 2.into());
    }

    #[test]
    fn rem() {
        let (_input, res) = math_expr("6 % 3").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 0.into());
    }

    #[test]
    fn wrapped() {
        let (_input, res) = math_expr("6   + (3 - ( 4g   ))").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 5.into());
    }

    #[test]
    fn mul_before_add() {
        let (_input, res) = math_expr("6 + 2 * 2").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 10.into());
    }

    #[test]
    fn div_before_sub() {
        let (_input, res) = math_expr("35 - 10 / 2").unwrap();
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 30.into());
    }

    #[test]
    fn order() {
        let (_input, res) = math_expr("4 + 2 * 3 / 6 - 5").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, 0.into());
    }

    #[test]
    fn together() {
        let (_input, res) = math_expr("4 + 2 * -(3 / 6) - -5 * (5 % 3)").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        assert_eq!(val, (4 + 2 * -(3 / 6) - -5 * (5 % 3)).into());
    }

    #[test]
    fn less() {
        let (_input, res) = math_expr("78 < 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }

    #[test]
    fn greater() {
        let (_input, res) = math_expr("78 > 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, false.into());
    }

    #[test]
    fn less_or_eq() {
        let (_input, res) = math_expr("100 <= 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }

    #[test]
    fn greater_or_eq() {
        let (_input, res) = math_expr("101 >= 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }

    #[test]
    fn equal() {
        let (_input, res) = math_expr("100 == 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }

    #[test]
    fn not_equal() {
        let (_input, res) = math_expr("70 + 30 != 100").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, false.into());
    }

    #[test]
    fn bit_and() {
        let (_input, res) = math_expr("0b1010 & 0b0110").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, 0b0010.into());
    }

    #[test]
    fn bit_or() {
        let (_input, res) = math_expr("0b1010 | 0b0110").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, 0b1110.into());
    }

    #[test]
    fn bit_xor() {
        let (_input, res) = math_expr("0b1010 ^ 0b0110").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, 0b1100.into());
    }

    #[test]
    fn bit_shl() {
        let (_input, res) = math_expr("0b0011 << 2").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, 0b1100.into());
    }

    #[test]
    fn bit_shr() {
        let (_input, res) = math_expr("0b1100 >> 3").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, 0b0001.into());
    }

    #[test]
    fn logical_and() {
        let (_input, res) = math_expr("5 && !false").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }

    #[test]
    fn logical_or() {
        let (_input, res) = math_expr("5 || !!(false)").unwrap();
        //println!("{res:?}");
        let mut graph = Graph::default();
        let val = Runtime::eval(&mut graph, res).unwrap();
        //println!("{val:?}");
        assert_eq!(val, true.into());
    }
}
