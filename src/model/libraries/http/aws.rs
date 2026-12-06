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

//! AWS event streams (`application/vnd.amazon.eventstream`, Ex. Bedrock's streamed answers): binary messages, each a
//! length, headers, and a payload. `Http::next(resp, 'aws')` reads them in every host with this code.

use bytes::{Buf, BytesMut};


/// A message: its `:event-type` (or `:exception-type`, or `:error-code`), its `:message-type` ('event',
/// 'exception', or 'error'), and its payload as text (JSON for Bedrock; an error's `:error-message`).
pub struct AwsEvent {
    pub event: String,
    pub kind: String,
    pub data: String,
}

/// The largest message it reads (AWS's limit is 16 MB): anything larger is a broken stream, not a message.
const MAX_MESSAGE: usize = 24 * 1024 * 1024;

/// The next whole message in `buffer` (taken out of it), or None until one has arrived. A message that can't be
/// read is an error. Checksums aren't checked: the connection (TLS) already is.
pub fn next_aws_event(buffer: &mut BytesMut) -> Option<Result<AwsEvent, String>> {
    if buffer.len() < 12 { return None; }
    let total = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    let headers_len = u32::from_be_bytes([buffer[4], buffer[5], buffer[6], buffer[7]]) as usize;
    if total < 16 || total > MAX_MESSAGE || headers_len > total - 16 {
        buffer.clear();
        return Some(Err(format!("an AWS event stream message with a bad length ({total} bytes)")));
    }
    if buffer.len() < total { return None; }
    let message = buffer.split_to(total);
    let mut headers = &message[12..12 + headers_len];
    let payload = &message[12 + headers_len..total - 4];

    let (mut event, mut kind, mut error) = (None, None, None);
    while headers.has_remaining() {
        let name_len = headers.get_u8() as usize;
        if headers.remaining() < name_len + 1 { return Some(Err("an AWS event stream header is cut off".into())); }
        let name = String::from_utf8_lossy(&headers[..name_len]).into_owned();
        headers.advance(name_len);
        let value = match headers.get_u8() {
            0 | 1 => None, // true, false
            2 => { skip(&mut headers, 1)?; None },
            3 => { skip(&mut headers, 2)?; None },
            4 => { skip(&mut headers, 4)?; None },
            5 | 8 => { skip(&mut headers, 8)?; None },
            9 => { skip(&mut headers, 16)?; None },
            6 | 7 => {
                if headers.remaining() < 2 { return Some(Err("an AWS event stream header is cut off".into())); }
                let len = headers.get_u16() as usize;
                if headers.remaining() < len { return Some(Err("an AWS event stream header is cut off".into())); }
                let text = String::from_utf8_lossy(&headers[..len]).into_owned();
                headers.advance(len);
                Some(text)
            },
            other => return Some(Err(format!("an AWS event stream header of an unknown type ({other})"))),
        };
        match (name.as_str(), value) {
            (":event-type", Some(value)) | (":exception-type", Some(value)) | (":error-code", Some(value)) => event = Some(value),
            (":message-type", Some(value)) => kind = Some(value),
            (":error-message", Some(value)) => error = Some(value),
            _ => {},
        }
    }
    let data = match error {
        Some(message) => message,
        None => String::from_utf8_lossy(payload).into_owned(),
    };
    Some(Ok(AwsEvent { event: event.unwrap_or_default(), kind: kind.unwrap_or_else(|| "event".into()), data }))
}

/// Skip a header value of a fixed size.
fn skip(headers: &mut &[u8], len: usize) -> Option<()> {
    if headers.remaining() < len { return None; }
    headers.advance(len);
    Some(())
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A message as AWS writes it (with zeros for the checksums, which aren't read).
    pub(crate) fn message(headers: &[(&str, &str)], payload: &str) -> Vec<u8> {
        let mut head = Vec::new();
        for (name, value) in headers {
            head.push(name.len() as u8);
            head.extend_from_slice(name.as_bytes());
            head.push(7);
            head.extend_from_slice(&(value.len() as u16).to_be_bytes());
            head.extend_from_slice(value.as_bytes());
        }
        let total = 12 + head.len() + payload.len() + 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(total as u32).to_be_bytes());
        out.extend_from_slice(&(head.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&head);
        out.extend_from_slice(payload.as_bytes());
        out.extend_from_slice(&[0; 4]);
        out
    }

    #[test]
    fn messages_as_they_arrive() {
        let first = message(&[(":event-type", "contentBlockDelta"), (":content-type", "application/json"), (":message-type", "event")], r#"{"delta":{"text":"Hi"}}"#);
        let second = message(&[(":exception-type", "throttlingException"), (":message-type", "exception")], r#"{"message":"slow down"}"#);
        let mut buffer = BytesMut::new();
        buffer.extend_from_slice(&first[..10]);
        assert!(next_aws_event(&mut buffer).is_none(), "not whole yet");
        buffer.extend_from_slice(&first[10..]);
        buffer.extend_from_slice(&second);
        let event = next_aws_event(&mut buffer).unwrap().unwrap();
        assert_eq!((event.event.as_str(), event.kind.as_str(), event.data.as_str()), ("contentBlockDelta", "event", r#"{"delta":{"text":"Hi"}}"#));
        let event = next_aws_event(&mut buffer).unwrap().unwrap();
        assert_eq!((event.event.as_str(), event.kind.as_str()), ("throttlingException", "exception"));
        assert!(next_aws_event(&mut buffer).is_none());
    }

    #[test]
    fn broken_streams_are_errors() {
        let mut buffer = BytesMut::from(&[0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        assert!(next_aws_event(&mut buffer).unwrap().is_err());
        let error = message(&[(":message-type", "error"), (":error-code", "InternalFailure"), (":error-message", "it broke")], "");
        let mut buffer = BytesMut::from(&error[..]);
        let event = next_aws_event(&mut buffer).unwrap().unwrap();
        assert_eq!((event.event.as_str(), event.kind.as_str(), event.data.as_str()), ("InternalFailure", "error", "it broke"));
    }
}
