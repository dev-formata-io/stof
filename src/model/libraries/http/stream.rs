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

//! Streamed response bodies (`Http::stream`, `Http::next`, `Http::close`).
//!
//! A stream belongs to its graph (one document can't read another's), and any process can read it. It stays open
//! until it's read to its end, closed, or the document goes away, or until the host call that opened it fails or is
//! stopped (see `HttpStreams::prune` and `HttpStreams::release`): a call that returns leaves its streams for later
//! calls to read (Ex. `ai.forward` opens a stream that `ai.forward_next` reads, one host call at a time). Natively the
//! body is read by a background task into a bounded channel, so a slow reader slows the download instead of filling
//! memory; without a tokio runtime, `next` reads from the connection itself.

use std::sync::{Arc, Weak};
use bytes::{Bytes, BytesMut};
use rustc_hash::FxHashMap;
use crate::runtime::{wake, WakeRef};
pub use super::sse::{SseEvent, SseState};


/// How many chunks a stream holds ahead of its reader before the download waits.
pub const STREAM_BUFFER: usize = 64;


#[derive(Default)]
/// A graph's open streams, by id.
pub struct HttpStreams {
    next: u64,
    streams: FxHashMap<u64, HttpStream>,
}
impl Clone for HttpStreams {
    /// A copy of a graph doesn't take its open streams.
    fn clone(&self) -> Self { Self::default() }
}
impl std::fmt::Debug for HttpStreams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HttpStreams({} open)", self.streams.len())
    }
}
impl HttpStreams {
    /// Add a stream, giving its id.
    pub fn insert(&mut self, stream: HttpStream) -> u64 {
        self.prune();
        self.next += 1;
        self.streams.insert(self.next, stream);
        self.next
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut HttpStream> {
        self.streams.get_mut(&id)
    }

    /// Close a stream (its download stops). Returns whether it was open.
    pub fn remove(&mut self, id: u64) -> bool {
        self.streams.remove(&id).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn len(&self) -> usize {
        self.streams.len()
    }

    /// Close the streams whose host call failed or was stopped (it's over, and didn't release them).
    pub fn prune(&mut self) {
        if self.streams.is_empty() { return; }
        self.streams.retain(|_, stream| stream.alive.as_ref().is_none_or(|alive| alive.upgrade().is_some()));
    }

    /// A host call returned: the streams it opened are the document's now, open for later calls to read.
    pub fn release(&mut self, call: &Arc<()>) {
        for stream in self.streams.values_mut() {
            if stream.alive.as_ref().is_some_and(|alive| std::ptr::eq(alive.as_ptr(), Arc::as_ptr(call))) {
                stream.alive = None;
            }
        }
    }
}


/// One streamed response body.
pub struct HttpStream {
    /// The host call that opened it (its runtime's token): closed if that's gone without releasing it. None once
    /// it's the document's.
    pub alive: Option<Weak<()>>,
    pub source: Source,
    /// Bytes read but not given out yet.
    pub buffer: BytesMut,
    /// The event being read (SSE).
    pub sse: SseState,
    /// The body has ended (or failed): nothing more will be read.
    pub ended: bool,
}
impl HttpStream {
    pub fn new(alive: Weak<()>, source: Source) -> Self {
        Self { alive: Some(alive), source, buffer: BytesMut::new(), sse: SseState::default(), ended: false }
    }
}


/// Where a stream's bytes come from.
pub enum Source {
    #[cfg(feature = "tokio")]
    /// A background task reading the body into a bounded channel.
    Channel {
        rx: tokio::sync::mpsc::Receiver<Result<Bytes, String>>,
        waiter: Waiter,
        task: Option<tokio::task::AbortHandle>,
    },
    /// The body read straight from the connection (no tokio runtime), up to `max` bytes in all.
    Blocking { response: Option<reqwest::blocking::Response>, read: usize, max: Option<usize> },
    /// The request failed before there was a body.
    Failed,
}
impl Drop for Source {
    fn drop(&mut self) {
        #[cfg(feature = "tokio")]
        if let Self::Channel { task: Some(task), .. } = self {
            task.abort(); // stop the download now (the connection closes), not when the channel next fills
        }
    }
}


#[derive(Clone, Default)]
/// Where a sleeping reader leaves its waker, for the background task to wake when something arrives.
pub struct Waiter(Arc<parking_lot::Mutex<Option<WakeRef>>>);
impl Waiter {
    /// Leave a waker to be woken by the next `notify`.
    pub fn set(&self, waker: WakeRef) {
        *self.0.lock() = Some(waker);
    }

    pub fn clear(&self) {
        *self.0.lock() = None;
    }

    /// Wake the reader waiting, if any.
    pub fn notify(&self) {
        if let Some(waker) = self.0.lock().take() { wake(&waker); }
    }
}
