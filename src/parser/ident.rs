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

use nom::{bytes::complete::{tag, take_while1}, character::complete::satisfy, combinator::{not, opt, peek, recognize}, sequence::terminated, AsChar, IResult, Parser};
use crate::parser::doc::StofParseError;


/// Parse an identifier.
/// Identifiers are used as function names, field names, variable names, etc.
/// A hyphen is part of a name when a letter, digit, `_`, or `@` follows it (`my-field`), so `i--` is `i` then `--`.
pub fn ident(input: &str) -> IResult<&str, &str, StofParseError> {
    let (_, first) = take_while1(|c| AsChar::is_alpha(c) || c == '_' || c == '@' || c == '<').parse(input)?;
    let mut end = first.len();
    let mut chars = input[end..].chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '@' || c == '<' || c == '>' {
            end += c.len_utf8();
        } else if c == '-' && chars.peek().is_some_and(|n| n.is_ascii_alphanumeric() || *n == '_' || *n == '@') {
            end += 1;
        } else {
            break;
        }
    }
    Ok((&input[end..], &input[..end]))
}


/// Parse an identifier.
/// Identifiers are used as function names, field names, variable names, etc.
pub fn ident_type(input: &str) -> IResult<&str, &str, StofParseError> {
    recognize(
(
            take_while1(|c| AsChar::is_alpha(c) || c == '_' || c == '@'),
            opt(take_while1(|c| AsChar::is_alphanum(c) || c == '_' || c == '@' || c == '-'))
        )
    ).parse(input)
}


#[cfg(test)]
mod tests {
    use crate::parser::ident::ident;

    #[test]
    fn ident_parse() {
        assert_eq!(ident("a").unwrap().1, "a");
        assert_eq!(ident("a1345: str").unwrap().1, "a1345");
        assert!(ident("1").is_err());
    }

    #[test]
    fn hyphens() {
        assert_eq!(ident("my-field: 1").unwrap().1, "my-field");
        assert_eq!(ident("api-key-2").unwrap().1, "api-key-2");
        assert_eq!(ident("a-_b").unwrap().1, "a-_b");
        assert_eq!(ident("i--;").unwrap(), ("--;", "i"));
        assert_eq!(ident("i-- + 1").unwrap().1, "i");
        assert_eq!(ident("a--b").unwrap().1, "a");
        assert_eq!(ident("x- 1").unwrap().1, "x");
    }

    #[test]
    fn start_underscore() {
        assert_eq!(ident("_a").unwrap().1, "_a");
        assert_eq!(ident("__a1345: str").unwrap().1, "__a1345");
    }

    #[test]
    fn start_at() {
        assert_eq!(ident("@a").unwrap().1, "@a");
        assert_eq!(ident("@a13@45: str").unwrap().1, "@a13@45");
    }
}


/// A keyword as a whole word: `loop` in `loop {` and `return` in `return x;`, never the start of a name (`looped`,
/// `returnValue`), which would otherwise read as the keyword followed by the rest of the name.
pub fn keyword<'a>(word: &'static str) -> impl Parser<&'a str, Output = &'a str, Error = StofParseError> {
    terminated(tag(word), not(peek(satisfy(|c: char| c.is_alphanumeric() || c == '_' || c == '@'))))
}
