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

use std::ops::Deref;
use colored::Colorize;
use imbl::vector;
use nanoid::nanoid;
use nom::{branch::alt, bytes::complete::{tag, take_until}, character::complete::{char, multispace0, multispace1, space0}, combinator::{map, opt, peek, recognize}, error::ParseError, sequence::{delimited, pair, preceded, terminated}, IResult, Parser};
use rustc_hash::FxHashMap;
use crate::{model::{Field, FieldDoc, SId, NOFIELD_FIELD_ATTR}, parser::{context::ParseContext, info::{Def, DefKind, DefSpan}, source, doc::{document_statement, err_fail, StofParseError}, expr::expr, ident::ident, parse_attributes, string::{double_string, single_string}, types::parse_type, whitespace::{doc_comment, whitespace}}, runtime::{Val, Variable}};


/// Parse a field into a parse context.
pub fn parse_field<'a>(input: &'a str, context: &mut ParseContext) -> IResult<&'a str, (), StofParseError> {
    let outer_start = input;

    // Doc comments & whitespace before a field definition
    let (input, mut comments) = doc_comment(input)?;

    let mut do_insert_field;
    let mut attributes = FxHashMap::default();
    let (input, (attrs, do_add_field)) = parse_attributes(input, context)?;
    for (k, v) in attrs { attributes.insert(k, v); }
    do_insert_field = do_add_field;

    let (input, more_comments) = doc_comment(input)?;
    if more_comments.len() > 0 { if comments.len() > 0 { comments.push('\n'); }  comments.push_str(&more_comments); }

    let (input, (attrs, do_add_field)) = parse_attributes(input, context)?;
    for (k, v) in attrs { attributes.insert(k, v); }
    do_insert_field = do_insert_field && do_add_field;
    let (input, _) = whitespace(input)?; // clean up anything more before signature...

    // Optionally a const field
    let (input, is_const) = opt(terminated(tag("const"), multispace0)).parse(input)?;

    // Type (optional) and name
    let signature = input;
    let (input, (field_type, name)) = alt((
        map(pair(terminated(parse_type, multispace1), alt((
            map(ident, |v| v.to_string()),
            double_string,
            single_string
        ))), |(ty, nm)| (Some(ty), nm)),
        map(alt((
            map(ident, |v| v.to_string()),
            double_string,
            single_string
        )), |nm| (None, nm))
    )).parse(input)?;
    let signature = &signature[..signature.len() - input.len()];

    // Separator
    let (input, _) = delimited(multispace0, char(':'), multispace0).parse(input)?;

    // A field can't take a function's name (Ex. a field `catalog` beside `fn catalog()`)
    if do_insert_field && context.name_taken(&name) == Some("fn") {
        return Err(nom::Err::Failure(StofParseError::from(format!("field '{name}' has the name of a function in the same object: a field and a function can't share a name"))));
    }

    // Value (variable)
    let value_start = input;
    let (input, mut value) = value(input, &name, context, &mut attributes, do_insert_field).map_err(err_fail)?;
    let value_end = input;
    if is_const.is_some() {
        value.mutable = false; // this field is const
    }
    let outline_only = context.info.as_ref().map(|info| info.outline_only).unwrap_or(false);
    if let Some(cast_type) = field_type.filter(|_| !outline_only) {
        let context_node = Some(context.self_ptr());
        if let Err(error) = value.cast(&cast_type, &mut context.graph, context_node) {
            let message = format!("'{name}' ({:?}) cannot be cast to type '{}': {}", value.read().deref(), cast_type.rt_type_of(&context.graph), error.to_string());
            return Err(nom::Err::Failure(StofParseError::from(format!("{} {message}", "field cast error:".dimmed()))));
        }
        value.vtype = Some(cast_type.into()); // keep the field this type when assigning in the future
    }

    // Optionally end the field declaration with a semicolon or a comma
    let (input, _) = opt(preceded(multispace0, alt((char(';'), char(','))))).parse(input).map_err(err_fail)?;
    let span = if context.info.is_some() { def_span(outer_start, signature, value_start, value_end, input) } else { None };

    // Check the do_insert_field, which will check attributes and profile for ignored fields and such after parsing
    if !do_insert_field {
        // If we just created an object, remove the entire thing from the graph!
        match value.read().deref() {
            Val::Obj(nref) => {
                let self_ptr = context.self_ptr();
                if nref.child_of(&context.graph, &self_ptr) && nref != &self_ptr {
                    context.graph.remove_node(nref, false);
                }
            },
            _ => {}
        }
        return Ok((input, ()));
    }

    // check for #[no-field] on an object value, which only creates the object, not a field in addition
    // this is typically done within/for the stof export
    if value.try_obj().is_some() && attributes.contains_key(NOFIELD_FIELD_ATTR.as_str()) {
        record_def(context, &name, signature, input, None, value.try_obj(), &comments, span);
        return Ok((input, ()));
    }
    
    // a new intent executor: look for it again when an intent runs (there may now be two, which is an error)
    if attributes.contains_key(crate::model::stof_std::intent::INTENTS_ATTR.as_str()) { context.graph.intent_executor = None; }

    // Instert the new field in the current parse context
    let obj = value.try_obj();
    let field = Field::new(value, Some(attributes));
    let self_ptr = context.self_ptr();
    let Some(field_ref) = context.graph.insert_stof_data(&self_ptr, &name, Box::new(field), None) else {
        let why = context.graph.take_seal_violation().map(|why| format!("sealed: {why}")).unwrap_or_else(|| "the object it belongs to no longer exists".into());
        return Err(nom::Err::Failure(StofParseError::from(format!("could not create field '{name}': {why}"))));
    };
    record_def(context, &name, signature, input, Some(field_ref.clone()), obj, &comments, span);

    // Insert the field doc comments also if requested
    if context.profile.docs && comments.len() > 0 {
        context.graph.insert_stof_data(&self_ptr, &format!("{name}_field_docs"), Box::new(FieldDoc {
            docs: comments,
            field: field_ref
        }), None);
    }

    Ok((input, ()))
}


/// Record a field definition (editor tooling only).
/// The signature is "name", "type name", or either with a quoted name.
fn record_def(context: &mut ParseContext, name: &str, signature: &str, end: &str, data: Option<crate::model::DataRef>, obj: Option<crate::model::NodeRef>, docs: &str, span: Option<DefSpan>) {
    if context.info.is_none() { return; }
    let mut name_offset = signature.rfind(char::is_whitespace).map(|index| index + 1).unwrap_or(0);
    for quote in ['"', '\''] {
        if signature.len() > 1 && signature.ends_with(quote) {
            name_offset = signature[..signature.len() - 1].rfind(quote).unwrap_or(0);
        }
    }
    let Some(start) = source::locate(&signature[name_offset..]) else { return; };
    let parent = context.self_ptr();
    if let Some(info) = &mut context.info {
        info.defs.push(Def { kind: DefKind::Field, name: name.to_string(), parent, data, obj, target: None, start, end: source::locate(end), docs: docs.to_string(), span });
    }
}


/// Byte offsets of a field definition (editor tooling only). The signature is "name", "type name", or either with
/// a quoted name; its end is the end of the name.
fn def_span(outer_start: &str, signature: &str, value_start: &str, value_end: &str, outer_end: &str) -> Option<DefSpan> {
    let mut name_offset = signature.rfind(char::is_whitespace).map(|index| index + 1).unwrap_or(0);
    for quote in ['"', '\'']{
        if signature.len() > 1 && signature.ends_with(quote) {
            name_offset = signature[..signature.len() - 1].rfind(quote).unwrap_or(0);
        }
    }
    let name_start = source::offset(&signature[name_offset..])?;
    let value_len = value_start.len().saturating_sub(value_end.len());
    let value_text = &value_start[..value_len];
    let value_start = source::offset(value_start)?;
    Some(DefSpan {
        outer_start: source::offset(outer_start)?,
        name_start,
        name_end: name_start + signature.len() - name_offset,
        value_start,
        value_end: value_start + value_text.trim_end().len(), // values can take the whitespace after them
        outer_end: source::offset(outer_end)?,
    })
}


/// Parse a field value.
/// With merge, an object value for a field that already holds a child object continues into that object.
fn value<'a>(input: &'a str, name: &str, context: &mut ParseContext, attributes: &mut FxHashMap<String, Val>, merge: bool) -> IResult<&'a str, Variable, StofParseError> {
    crate::parser::doc::nested(input, || value_inner(input, name, context, attributes, merge))
}
fn value_inner<'a>(input: &'a str, name: &str, context: &mut ParseContext, attributes: &mut FxHashMap<String, Val>, merge: bool) -> IResult<&'a str, Variable, StofParseError> {
    // Try an object value first
    let obj_res = object_value(input, name, context, attributes, merge);
    match obj_res {
        Ok((input, var)) => {
            return Ok((input, var));
        },
        Err(error) => {
            match error {
                nom::Err::Failure(_) => {
                    return Err(error);
                },
                _ => {} // keep trying the others
            }
        }
    }

    // Try an array value next
    let arr_res = array_value(input, name, context);
    match arr_res {
        Ok((input, var)) => {
            return Ok((input, var));
        },
        Err(error) => {
            match error {
                nom::Err::Failure(_) => {
                    return Err(error);
                },
                _ => {} // keep trying the others
            }
        }
    }

    // Finally try an expression (not run when only the definitions matter: see parser::edit)
    let (input, expr) = expr(input)?;
    if context.info.as_ref().map(|info| info.outline_only).unwrap_or(false) {
        return Ok((input, Variable::val(Val::Null)));
    }
    match context.eval(expr) {
        Ok(val) => {
            Ok((input, Variable::val(val)))
        },
        Err(err) => {
            Err(nom::Err::Error(StofParseError::from(err.to_string())))
        }
    }
}


/// Array value.
fn array_value<'a>(input: &'a str, _name: &str, context: &mut ParseContext) -> IResult<&'a str, Variable, StofParseError> {
    let (input, _) = char('[')(input)?;
    let (mut input, _) = whitespace(input)?;
    let mut values = vector![];
    let mut default_attrs = FxHashMap::default();
    loop {
        let res = value(input, &nanoid!(17), context, &mut default_attrs, false);
        match res {
            Ok((rest, var)) => {
                input = rest;
                values.push_back(var.into_item());
            },
            Err(error) => {
                return Err(error); // not a valid value
            },
        }

        let (rest, del) = alt((
            preceded(whitespace, recognize((tag(","), preceded(whitespace, tag("]"))))),
            delimited(whitespace, tag(","), whitespace),
            preceded(whitespace, tag("]"))
        )).parse(input)?;
        input = rest;
        if del.contains(']') { break; } // end of the array
    }
    Ok((input, Variable::val(Val::List(Box::new(values)))))
}


/// Create a new object and parse it for this field's value.
fn object_value<'a>(input: &'a str, name: &str, context: &mut ParseContext, attributes: &mut FxHashMap<String, Val>, merge: bool) -> IResult<&'a str, Variable, StofParseError> {
    let (input, _) = char('{')(input)?;
    if context.profile.untrusted && attributes.contains_key(crate::model::PROTOTYPE_TYPE_ATTR.as_str()) {
        return Err(nom::Err::Failure(StofParseError::from(format!("untrusted source can't declare types (#[type] {name}): types are found by name across the document"))));
    }

    // Optional custom object ID - not recommended unless you know what you're doing
    let (mut input, custom_id) = opt(delimited(
        space0,
        delimited(char('('), take_until(")"), char(')')),
        whitespace,
    )).parse(input)?;
    let mut cid = None;
    if let Some(id) = custom_id { cid = Some(SId::from(id)); }

    // Parsing into an object that already has this object field (Ex. the same source parsed twice):
    // continue into the existing object, like the parse does for the object it started in.
    let mut existing = None;
    if merge && cid.is_none() {
        let self_ptr = context.self_ptr();
        existing = Field::child_obj(&context.graph, &self_ptr, name);
    }
    let mut value = match existing {
        Some((obj, field_attributes)) => context.push_existing_self(name, obj, field_attributes, attributes),
        None => context.push_self(name, attributes, cid),
    };
    if !input.starts_with('}') { // account for an empty object case "{}"
        loop {
            let res = document_statement(input, context);
            match res {
                Ok((rest, _)) => {
                    if rest.is_empty() || rest.len() == input.len() {
                        // end of input (or no progress) before the closing brace: was an endless loop
                        context.pop_self();
                        return Err(nom::Err::Failure(StofParseError::from_char(rest, '}')));
                    }
                    input = rest;
                    if input.starts_with('}') {
                        break;
                    }
                },
                Err(error) => {
                    return Err(error);
                }
            }
        }
    }
    context.pop_self();
    if let Err(error) = context.post_init_obj(&value, attributes) {
        return Err(nom::Err::Failure(StofParseError::from(format!("'{name}' could not be initialized: {error}"))));
    }
    let (input, _) = char('}')(input)?;

    // Peek at the next value, if its async, then don't do the as below...
    let (input, peek_async) = opt(peek(preceded(multispace0, tag("async")))).parse(input)?;
    if peek_async.is_some() {
        return Ok((input, value));
    }

    // Optional object cast at the end (useful when creating arrays especially)
    let (input, cast_type) = opt(preceded(preceded(multispace0, tag("as")), preceded(multispace0, parse_type))).parse(input)?;
    let outline_only = context.info.as_ref().map(|info| info.outline_only).unwrap_or(false);
    if let Some(cast_type) = cast_type.filter(|_| !outline_only) {
        let context_node = Some(context.self_ptr());
        if let Err(error) = value.cast(&cast_type, &mut context.graph, context_node) {
            let message = format!("'{}' cannot be cast to type '{}': {}", name, cast_type.rt_type_of(&context.graph), error.to_string());
            return Err(nom::Err::Failure(StofParseError::from(format!("{} {message}", "field obj cast 'as':".dimmed()))));
        }
    }

    Ok((input, value))
}


#[cfg(test)]
mod tests {
    use crate::{model::{Graph, Profile}, parser::{context::ParseContext, field::parse_field}};

    #[test]
    fn basic_field() {
        let mut graph = Graph::default();
        {
            let mut context = ParseContext::new(&mut graph, Profile::docs(true));
            let (_input, ()) = parse_field(r#"
    
            // This is an ignored comment
            #[test('hello')]
            /**
             * # This is a test field.
             */
            #[another] // heres another ignored comment.
            const field: {
                subfield: 56;
            }

            "#, &mut context).unwrap();
        }

    }
}
