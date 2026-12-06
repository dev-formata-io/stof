//
// Copyright 2026 Formata, Inc. All rights reserved.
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

//! The BPE algorithm: split text into pieces with a pattern, then merge each piece's bytes by rank (the same
//! algorithm as OpenAI's tiktoken, so counts match it exactly for the same vocabulary and pattern).

use std::{hash::Hasher, sync::OnceLock};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use regex::Regex;
use rustc_hash::FxHasher;


/// The `o200k_base` split pattern, the default.
pub const DEFAULT_PATTERN: &str = concat!(
    r"[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]*[\p{Ll}\p{Lm}\p{Lo}\p{M}]+(?i:'s|'t|'re|'ve|'m|'ll|'d)?",
    r"|[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]+[\p{Ll}\p{Lm}\p{Lo}\p{M}]*(?i:'s|'t|'re|'ve|'m|'ll|'d)?",
    r"|\p{N}{1,3}",
    r"| ?[^\s\p{L}\p{N}]+[\r\n/]*",
    r"|\s*[\r\n]+",
    r"|\s+(?!\S)",
    r"|\s+",
);

/// The one lookahead the patterns use, and what must follow it.
const LOOKAHEAD: &str = r"|\s+(?!\S)";
const AFTER_LOOKAHEAD: &str = r"|\s+";

const NO_RANK: u32 = u32::MAX;


/// The default pattern, compiled once (for estimates, which have no vocabulary).
pub fn default_split() -> &'static Result<Split, String> {
    static SPLIT: OnceLock<Result<Split, String>> = OnceLock::new();
    SPLIT.get_or_init(|| Split::new(DEFAULT_PATTERN))
}

/// Estimate the tokens of `text` without a vocabulary: split it like a real count, then estimate each piece from its
/// length and kind. Tuned against `o200k_base` (within a few percent on code and prose; chars / 4 is off by ~10%).
pub fn estimate(split: &Split, text: &str) -> usize {
    let mut total = 0.0;
    split.each(text, |piece| total += estimate_piece(piece));
    total.round() as usize
}

fn estimate_piece(piece: &str) -> f64 {
    if piece.is_ascii() {
        let len = piece.len() as f64;
        if piece.bytes().all(|b| b.is_ascii_whitespace() || b.is_ascii_digit()) { return 1.0; } // runs and 1-3 digits
        if piece.bytes().any(|b| b.is_ascii_alphabetic()) { return 1.0 + (len - 7.0).max(0.0) / 6.0; } // words
        return 1.0 + (len - 4.0).max(0.0) * 0.45; // punctuation
    }
    let (mut other, mut ascii): (f64, f64) = (0.0, 0.0);
    for c in piece.chars() { if c.is_ascii() { ascii += 1.0; } else { other += 1.0; } }
    (other * 0.8 + ascii / 6.0).max(1.0)
}


/// A loaded vocabulary: ranks by bytes and the compiled split pattern.
pub struct BpeCore {
    ranks: Ranks,
    split: Split,
}

/// Ranks by token bytes, packed: every token's bytes in one buffer, an entry per token (where its bytes are, and its
/// rank), and an open-addressed table of entry indexes. About 6 MB for `o200k_base` (200k tokens), where a map of
/// separately allocated tokens is over 30 MB.
struct Ranks {
    bytes: Vec<u8>,
    entries: Vec<Entry>,
    slots: Vec<u32>,
    mask: usize,
    by_rank: OnceLock<Vec<u32>>,
}

#[derive(Clone, Copy)]
struct Entry {
    start: u32,
    len: u32,
    rank: u32,
}

const EMPTY: u32 = u32::MAX;

impl Ranks {
    fn new(tokens: usize) -> Self {
        let size = (tokens.max(1) * 2).next_power_of_two();
        Self { bytes: Vec::new(), entries: Vec::with_capacity(tokens), slots: vec![EMPTY; size], mask: size - 1, by_rank: OnceLock::new() }
    }

    fn hash(token: &[u8]) -> usize {
        let mut hasher = FxHasher::default();
        hasher.write(token);
        hasher.finish() as usize
    }

    fn token(&self, entry: &Entry) -> &[u8] {
        &self.bytes[entry.start as usize..(entry.start + entry.len) as usize]
    }

    /// The slot a token is in, or the empty slot it would go in.
    fn slot(&self, token: &[u8]) -> usize {
        let mut slot = Self::hash(token) & self.mask;
        loop {
            let index = self.slots[slot];
            if index == EMPTY || self.token(&self.entries[index as usize]) == token { return slot; }
            slot = (slot + 1) & self.mask;
        }
    }

    /// Add a token (the same bytes again take the later rank). The table is sized for the token count given.
    fn insert(&mut self, token: &[u8], rank: u32) {
        let slot = self.slot(token);
        if self.slots[slot] != EMPTY {
            self.entries[self.slots[slot] as usize].rank = rank;
            return;
        }
        let entry = Entry { start: self.bytes.len() as u32, len: token.len() as u32, rank };
        self.bytes.extend_from_slice(token);
        self.slots[slot] = self.entries.len() as u32;
        self.entries.push(entry);
    }

    #[inline]
    fn get(&self, token: &[u8]) -> Option<u32> {
        let index = self.slots[self.slot(token)];
        if index == EMPTY { None } else { Some(self.entries[index as usize].rank) }
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    /// A token's bytes by its rank (an index built on first use, for decoding).
    fn bytes_of(&self, rank: u32) -> Option<&[u8]> {
        let by_rank = self.by_rank.get_or_init(|| {
            let top = self.entries.iter().map(|entry| entry.rank).max().unwrap_or(0) as usize;
            let mut by_rank = vec![EMPTY; top + 1];
            for (index, entry) in self.entries.iter().enumerate() { by_rank[entry.rank as usize] = index as u32; }
            by_rank
        });
        let index = *by_rank.get(rank as usize)?;
        if index == EMPTY { None } else { Some(self.token(&self.entries[index as usize])) }
    }
}

/// The split pattern. Rust's regex has no lookahead, so a pattern ending `|\s+(?!\S)|\s+` runs as `before|\s+`, and a
/// run of whitespace that no earlier alternative matched gives its last character to the next piece when text
/// follows it (which is exactly what `\s+(?!\S)` does).
pub struct Split {
    full: Regex,
    before: Option<Regex>,
}

impl Split {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let lookaround = |text: &str| ["(?=", "(?!", "(?<=", "(?<!"].iter().any(|look| text.contains(look));
        let unsupported = || format!("the pattern can use one lookahead, as OpenAI's patterns do: ending with `{}{}`", &LOOKAHEAD[1..], AFTER_LOOKAHEAD);
        if let Some(at) = pattern.find(LOOKAHEAD) {
            let before = &pattern[..at];
            let after = &pattern[at + LOOKAHEAD.len()..];
            if after != AFTER_LOOKAHEAD || lookaround(before) { return Err(unsupported()); }
            let full = Regex::new(&format!("{before}{AFTER_LOOKAHEAD}")).map_err(|error| format!("bad pattern: {error}"))?;
            let before = Regex::new(before).map_err(|error| format!("bad pattern: {error}"))?;
            return Ok(Self { full, before: Some(before) });
        }
        if lookaround(pattern) { return Err(unsupported()); }
        let full = Regex::new(pattern).map_err(|error| format!("bad pattern: {error}"))?;
        Ok(Self { full, before: None })
    }

    /// Calls `piece` with each piece of `text`, in order.
    fn each<'a>(&self, text: &'a str, mut piece: impl FnMut(&'a str)) {
        let mut at = 0;
        while at < text.len() {
            let Some(found) = self.full.find_at(text, at) else { break };
            let (start, mut end) = (found.start(), found.end());
            if end == start { break; } // patterns that can match nothing would loop forever
            if let Some(before) = &self.before {
                let piece = found.as_str();
                if piece.chars().all(char::is_whitespace) && text[end..].chars().next().is_some_and(|next| !next.is_whitespace()) {
                    let earlier = before.find_at(&text[..end], start).is_some_and(|m| m.start() == start && m.end() == end);
                    if !earlier {
                        if let Some(last) = piece.chars().last() {
                            if piece.len() > last.len_utf8() { end -= last.len_utf8(); }
                        }
                    }
                }
            }
            piece(&text[start..end]);
            at = end;
        }
    }
}

impl BpeCore {
    /// Load a tiktoken vocabulary (`<base64 bytes> <rank>` per line) with a split pattern.
    pub fn new(vocab: &[u8], pattern: &str) -> Result<Self, String> {
        let text = std::str::from_utf8(vocab).map_err(|_| "the vocabulary isn't a tiktoken file (it isn't text)".to_string())?;
        let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
        let mut ranks = Ranks::new(lines);
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() { continue; }
            let bad = || format!("line {} of the vocabulary isn't `<base64 bytes> <rank>`", number + 1);
            let (token, rank) = line.split_once(' ').ok_or_else(bad)?;
            let token = STANDARD.decode(token).map_err(|_| bad())?;
            let rank = rank.trim().parse::<u32>().map_err(|_| bad())?;
            if rank == NO_RANK { return Err(bad()); }
            ranks.insert(&token, rank);
        }
        if ranks.len() == 0 { return Err("the vocabulary is empty".into()); }
        ranks.bytes.shrink_to_fit();
        Ok(Self { ranks, split: Split::new(pattern)? })
    }

    /// How many tokens in this vocabulary.
    pub fn len(&self) -> usize {
        self.ranks.len()
    }

    /// How many tokens `text` is.
    pub fn count(&self, text: &str) -> usize {
        let mut count = 0;
        self.split.each(text, |piece| {
            let bytes = piece.as_bytes();
            if self.ranks.get(bytes).is_some() { count += 1; }
            else { count += self.merge(bytes).len() - 1; }
        });
        count
    }

    /// The token ids for `text`.
    pub fn encode(&self, text: &str) -> Result<Vec<u32>, String> {
        let mut tokens = Vec::new();
        let mut missing = None;
        self.split.each(text, |piece| {
            let bytes = piece.as_bytes();
            if let Some(rank) = self.ranks.get(bytes) { tokens.push(rank); return; }
            let parts = self.merge(bytes);
            for window in parts.windows(2) {
                match self.ranks.get(&bytes[window[0].0..window[1].0]) {
                    Some(rank) => tokens.push(rank),
                    None => if missing.is_none() { missing = Some(piece.to_string()); },
                }
            }
        });
        match missing {
            Some(piece) => Err(format!("the vocabulary can't spell {piece:?} (it's missing some single bytes)")),
            None => Ok(tokens),
        }
    }

    /// The text for token ids.
    pub fn decode(&self, tokens: &[u32]) -> Result<String, String> {
        let mut bytes = Vec::new();
        for token in tokens {
            match self.ranks.bytes_of(*token) {
                Some(token) => bytes.extend_from_slice(token),
                None => return Err(format!("the vocabulary has no token {token}")),
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Merge a piece's bytes by rank, lowest first: the boundaries left (start offsets, then the end).
    fn merge(&self, piece: &[u8]) -> Vec<(usize, u32)> {
        let rank_of = |parts: &[(usize, u32)], i: usize| -> u32 {
            if i + 3 < parts.len() { self.ranks.get(&piece[parts[i].0..parts[i + 3].0]).unwrap_or(NO_RANK) } else { NO_RANK }
        };
        let mut parts: Vec<(usize, u32)> = Vec::with_capacity(piece.len() + 1);
        let mut min = (NO_RANK, usize::MAX);
        for i in 0..piece.len().saturating_sub(1) {
            let rank = self.ranks.get(&piece[i..i + 2]).unwrap_or(NO_RANK);
            if rank < min.0 { min = (rank, i); }
            parts.push((i, rank));
        }
        if !piece.is_empty() { parts.push((piece.len() - 1, NO_RANK)); }
        parts.push((piece.len(), NO_RANK));

        while min.0 != NO_RANK {
            let i = min.1;
            if i > 0 { parts[i - 1].1 = rank_of(&parts, i - 1); }
            parts[i].1 = rank_of(&parts, i);
            parts.remove(i + 1);
            min = (NO_RANK, usize::MAX);
            for (i, &(_, rank)) in parts[..parts.len() - 1].iter().enumerate() {
                if rank < min.0 { min = (rank, i); }
            }
        }
        parts
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A small vocabulary: every byte, then merges. Ranks are the merge order.
    fn tiny() -> BpeCore {
        let mut lines = Vec::new();
        for byte in 0..=255u8 { lines.push(format!("{} {}", STANDARD.encode([byte]), byte)); }
        for (rank, token) in ["he", "ll", "hell", "hello", " w", "or", " wor", "ld", " world"].iter().enumerate() {
            lines.push(format!("{} {}", STANDARD.encode(token), 256 + rank));
        }
        BpeCore::new(lines.join("\n").as_bytes(), DEFAULT_PATTERN).unwrap()
    }

    fn pieces(split: &Split, text: &str) -> Vec<String> {
        let mut out = vec![];
        split.each(text, |piece| out.push(piece.to_string()));
        out
    }

    #[test]
    fn merges_by_rank() {
        let bpe = tiny();
        assert_eq!(bpe.encode("hello world").unwrap(), vec![256 + 3, 256 + 8]);
        assert_eq!(bpe.count("hello world"), 2);
        assert_eq!(bpe.count("helo"), 3); // he, l, o
        assert_eq!(bpe.decode(&bpe.encode("hello world, again").unwrap()).unwrap(), "hello world, again");
    }

    #[test]
    fn count_matches_encode() {
        let bpe = tiny();
        for text in ["", "hello", "hello  world\n\n  x", "héllo wörld 123456 ...", "  leading and trailing  "] {
            assert_eq!(bpe.count(text), bpe.encode(text).unwrap().len(), "{text:?}");
        }
    }

    #[test]
    fn trailing_whitespace_rule() {
        // `\s+(?!\S)`: a run of spaces before a word leaves its last space to the word.
        let split = Split::new(DEFAULT_PATTERN).unwrap();
        assert_eq!(pieces(&split, "a   b"), vec!["a", "  ", " b"]);
        assert_eq!(pieces(&split, "a \tb"), vec!["a", " ", "\tb"]);
        assert_eq!(pieces(&split, "a   "), vec!["a", "   "]); // nothing follows: the whole run
        // newlines are matched by `\s*[\r\n]+` first, so that run keeps all of it
        assert_eq!(pieces(&split, "a\n\nb"), vec!["a", "\n\n", "b"]);
        assert_eq!(pieces(&split, "a  \n  b"), vec!["a", "  \n", " ", " b"]);
        // a pattern without the newline rule (r50k) still leaves the last space
        let r50k = Split::new(r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+").unwrap();
        assert_eq!(pieces(&r50k, "a\n\nb"), vec!["a", "\n", "\n", "b"]);
    }

    #[test]
    fn estimates_without_a_vocabulary() {
        let split = Split::new(DEFAULT_PATTERN).unwrap();
        assert_eq!(estimate(&split, ""), 0);
        assert_eq!(estimate(&split, "hello world"), 2);
        assert_eq!(estimate(&split, "123456"), 2); // digits split in threes
        assert_eq!(estimate(&split, "internationalization"), 3); // long words cost more
        assert_eq!(estimate(&split, "日本語のテキスト"), 6); // most non-ASCII characters are close to a token each
    }

    #[test]
    fn rejects_other_lookarounds() {
        assert!(Split::new(r"(?=a)b|\s+(?!\S)|\s+").is_err());
        assert!(Split::new(r"a|\s+(?!\S)").is_err());
        assert!(Split::new(r"a(?!b)").is_err());
        assert!(BpeCore::new(b"not base64 at all", DEFAULT_PATTERN).is_err());
        assert!(BpeCore::new(b"", DEFAULT_PATTERN).is_err());
    }
}
