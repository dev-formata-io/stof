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

//! Server-sent events (`Http::next(resp, 'sse')`): one parser for every host (the JavaScript host uses it through
//! `StofSse`), so a stream reads the same everywhere.

use bytes::BytesMut;


#[derive(Default)]
/// The server-sent event being read: the fields seen since the last one was given out.
pub struct SseState {
    event: Option<String>,
    data: String,
    has_data: bool,
    /// The last event ID (kept from event to event, as the spec says).
    last_id: Option<String>,
}

/// A server-sent event.
pub struct SseEvent {
    pub event: String,
    pub data: String,
    pub id: Option<String>,
}

impl SseState {
    /// The next whole event in the buffer (consuming what it read), if there is one. `ended` says no more bytes
    /// are coming, so a final line without its line break is still read (an event never closed by a blank line
    /// isn't given out, as the spec says).
    pub fn next_event(&mut self, buffer: &mut BytesMut, ended: bool) -> Option<SseEvent> {
        loop {
            let Some(end) = buffer.iter().position(|b| *b == b'\n' || *b == b'\r') else {
                if ended && !buffer.is_empty() {
                    let line = buffer.split();
                    self.field(&line);
                }
                return None;
            };
            // a \r at the very end might be the first half of \r\n: wait for the next byte
            if buffer[end] == b'\r' && end + 1 == buffer.len() && !ended { return None; }
            let line = buffer.split_to(end);
            let skip = if buffer.len() >= 2 && buffer[0] == b'\r' && buffer[1] == b'\n' { 2 } else { 1 };
            let _ = buffer.split_to(skip);

            if line.is_empty() {
                // a blank line ends an event (one with no data isn't given out)
                if !self.has_data {
                    self.event = None;
                    continue;
                }
                let mut data = std::mem::take(&mut self.data);
                if data.ends_with('\n') { data.pop(); }
                self.has_data = false;
                let event = self.event.take().filter(|e| !e.is_empty()).unwrap_or_else(|| "message".into());
                return Some(SseEvent { event, data, id: self.last_id.clone() });
            }
            self.field(&line);
        }
    }

    /// Read one line of an event.
    fn field(&mut self, line: &[u8]) {
        if line.first() == Some(&b':') { return; } // a comment (Ex. a keep-alive)
        let line = String::from_utf8_lossy(line);
        let (name, value) = match line.find(':') {
            Some(i) => {
                let value = &line[i + 1..];
                (&line[..i], value.strip_prefix(' ').unwrap_or(value))
            },
            None => (line.as_ref(), ""),
        };
        match name {
            "event" => self.event = Some(value.to_string()),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_data = true;
            },
            "id" => if !value.contains('\0') { self.last_id = Some(value.to_string()); },
            _ => {}, // "retry" and anything else
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn events(chunks: &[&str]) -> Vec<(String, String, Option<String>)> {
        let mut state = SseState::default();
        let mut buffer = BytesMut::new();
        let mut out = Vec::new();
        for (i, chunk) in chunks.iter().enumerate() {
            buffer.extend_from_slice(chunk.as_bytes());
            let ended = i + 1 == chunks.len();
            while let Some(ev) = state.next_event(&mut buffer, ended) {
                out.push((ev.event, ev.data, ev.id));
            }
        }
        out
    }

    #[test]
    fn sse_fields_and_defaults() {
        let out = events(&["event: delta\ndata: {\"a\":1}\n\ndata: plain\n\n"]);
        assert_eq!(out, vec![
            ("delta".into(), "{\"a\":1}".into(), None),
            ("message".into(), "plain".into(), None),
        ]);
    }

    #[test]
    fn sse_split_anywhere() {
        // the same stream, cut at every byte
        let text = "event: a\r\ndata: one\r\ndata: two\r\n\r\n: keep-alive\r\nid: 7\r\ndata:three\r\r";
        let whole = events(&[text]);
        assert_eq!(whole, vec![
            ("a".into(), "one\ntwo".into(), None),
            ("message".into(), "three".into(), Some("7".into())),
        ]);
        let bytes: Vec<String> = text.chars().map(|c| c.to_string()).collect();
        let pieces: Vec<&str> = bytes.iter().map(|s| s.as_str()).collect();
        assert_eq!(events(&pieces), whole);
    }

    #[test]
    fn sse_edges() {
        // no data: not given out; the id carries over; an unterminated event at the end is dropped
        let out = events(&["event: ping\n\nid: 1\ndata: x\n\ndata: y\n\ndata: cut"]);
        assert_eq!(out, vec![
            ("message".into(), "x".into(), Some("1".into())),
            ("message".into(), "y".into(), Some("1".into())),
        ]);
        // a field with no colon, an empty data line, and unicode split across chunks
        let out = events(&["data\ndata: é", "t\u{e9}\n\n"]);
        assert_eq!(out, vec![("message".into(), "\nét\u{e9}".into(), None)]);
    }
}
