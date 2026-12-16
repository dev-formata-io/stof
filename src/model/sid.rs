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

use arcstr::ArcStr;
use compact_str::CompactString;
use std::{fmt::{self, Display}, ops::Deref};
use serde::{Deserialize, Deserializer, Serialize, Serializer};


/// The characters of a new id: nanoid's URL-safe alphabet, in its order. There are 64, so each random byte picks one
/// by its low 6 bits, every character equally likely (as the nanoid algorithm picks them, with no byte skipped).
const ID_CHARS: &[u8; 64] = b"_-0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// The length of a new id.
const ID_LEN: usize = 14;

/// Random bytes for ids, `len` of them (at most 4096) handed to `f`. They come from the OS's secure generator, drawn
/// 4 KiB at a time into a per-thread buffer instead of asking the OS for every id (ids are made for every object and
/// process). Each byte is used once. The buffer belongs to the process
/// that drew it: a forked child (Ex. a Python worker forked after loading a document) draws its own, or it would make
/// the same ids as its parent and every sibling. Not for keys: a key's bytes shouldn't sit in a buffer.
fn with_random<R>(len: usize, f: impl FnOnce(&[u8]) -> R) -> R {
    const BUFFER: usize = 4096;
    thread_local! {
        static RANDOM: std::cell::RefCell<(Vec<u8>, usize, u32)> = const { std::cell::RefCell::new((Vec::new(), 0, 0)) };
    }
    RANDOM.with(|random| {
        let mut random = random.borrow_mut();
        let pid = process_id();
        if random.0.len() - random.1 < len || random.2 != pid {
            *random = (os_random(BUFFER.max(len)), 0, pid);
        }
        let start = random.1;
        random.1 += len;
        f(&random.0[start..start + len])
    })
}

/// A new random id's characters: 14 random bytes, each picking a character, made in place (no allocation).
fn random_id() -> [u8; ID_LEN] {
    with_random(ID_LEN, |bytes| {
        let mut id = [0u8; ID_LEN];
        for (char, byte) in id.iter_mut().zip(bytes) {
            *char = ID_CHARS[(*byte & 63) as usize];
        }
        id
    })
}

/// A random URL-safe string of `len` characters, the same as `nanoid!(len)` (its alphabet, every character equally
/// likely), from the shared buffer above. For names Stof makes (Ex. an object made while parsing) and `Std::nanoid`.
pub(crate) fn random_string(len: usize) -> String {
    with_random(len, |bytes| bytes.iter().map(|byte| ID_CHARS[(*byte & 63) as usize] as char).collect())
}

/// Random bytes from the shared buffer above (Ex. for `Std::random`). Not for keys.
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    with_random(N, |bytes| {
        let mut out = [0u8; N];
        out.copy_from_slice(bytes);
        out
    })
}

/// `len` random bytes straight from the OS's secure generator (`getrandom`; the browser's crypto in the wasm build).
pub(crate) fn os_random(len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    getrandom::getrandom(&mut bytes).expect("the OS's random generator is unavailable");
    bytes
}

#[inline(always)]
/// This process's id, to tell a forked child from its parent (wasm has one process and never forks).
fn process_id() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    { std::process::id() }
    #[cfg(target_arch = "wasm32")]
    { 0 }
}

/// Stof ID - Optimized string-based identifier
/// 
/// Uses CompactString for:
/// - Zero heap allocation for strings ≤23 bytes (most IDs)
/// - Cheap cloning (inline or refcounted)
/// - Human-readable identifiers
/// - Paths, names, and generated IDs
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SId(pub CompactString);
impl SId {
    /// Create a new random ID (14 chars, fits inline!)
    #[inline]
    pub fn new() -> Self {
        let id = random_id();
        // always ASCII (see ID_CHARS)
        Self(CompactString::new(std::str::from_utf8(&id).unwrap_or_default()))
    }

    /// Create from any string value
    #[inline]
    pub fn from_str(s: impl AsRef<str>) -> Self {
        Self(CompactString::new(s))
    }

    /// Get as string slice
    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Length in bytes
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Check if stored inline (no heap allocation)
    /// Most paths and all generated IDs will be inline!
    #[inline]
    pub fn is_inline(&self) -> bool {
        !self.0.is_heap_allocated()
    }

    /// Memory diagnostics
    pub fn memory_info(&self) -> String {
        format!(
            "len={}, inline={}, heap={}",
            self.len(),
            self.is_inline(),
            if self.is_inline() { 0 } else { self.len() }
        )
    }
}
impl Default for SId {
    fn default() -> Self {
        Self::new()
    }
}

impl Display for SId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Deref for SId {
    type Target = str;
    
    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl AsRef<str> for SId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for SId {
    fn from(s: &str) -> Self {
        Self::from_str(s)
    }
}

impl From<String> for SId {
    fn from(s: String) -> Self {
        Self(CompactString::from(s))
    }
}

impl From<CompactString> for SId {
    fn from(s: CompactString) -> Self {
        Self(s)
    }
}

impl From<&String> for SId {
    fn from(s: &String) -> Self {
        Self::from_str(s)
    }
}

impl From<ArcStr> for SId {
    fn from(value: ArcStr) -> Self {
        Self::from_str(&value)
    }
}

impl From<&ArcStr> for SId {
    fn from(value: &ArcStr) -> Self {
        Self::from_str(&value)
    }
}

impl From<&SId> for SId {
    fn from(value: &SId) -> Self {
        value.clone()
    }
}


// Serialize as a simple string
impl Serialize for SId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

// Deserialize from either old Bytes format or new string format
impl<'de> Deserialize<'de> for SId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::de::{self, Visitor};
        
        struct SIdVisitor;
        
        impl<'de> Visitor<'de> for SIdVisitor {
            type Value = SId;
            
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a string or bytes representing an SId")
            }
            
            // New format: direct string (most common)
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(SId::from_str(v))
            }
            
            // New format: owned string
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(SId::from(v))
            }
            
            // Old format: Bytes serialized as bytes (some formats)
            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let s = std::str::from_utf8(v)
                    .map_err(|_| de::Error::custom("invalid UTF-8 in SId bytes"))?;
                Ok(SId::from_str(s))
            }
            
            // Old format: Bytes serialized as byte buffer
            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let s = String::from_utf8(v)
                    .map_err(|e| de::Error::custom(format!("invalid UTF-8 in SId: {}", e)))?;
                Ok(SId::from(s))
            }
        }
        
        // Use deserialize_string for bincode (schema-based)
        // This is more efficient and works because both Bytes and String
        // serialize identically in bincode
        if deserializer.is_human_readable() {
            // For human-readable formats (JSON, YAML, etc.), use visitor
            // to handle potential different representations
            deserializer.deserialize_str(SIdVisitor)
        } else {
            // For binary formats (bincode, postcard, etc.), just deserialize as String
            // This is faster and works because the binary representation is identical
            let s = String::deserialize(deserializer)?;
            Ok(SId::from(s))
        }
    }
}


#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use serde::Serialize;
    use crate::model::SId;
    use super::{random_string, random_bytes, ID_CHARS};

    #[test]
    fn default() {
        let id = SId::default();
        assert_eq!(id.len(), 14);
    }

    #[test]
    fn new_ids_are_unique_and_url_safe() {
        // ids come from a per-thread buffer of random bytes: none repeat, on one thread or several
        let mut seen = std::collections::HashSet::new();
        for _ in 0..100_000 {
            let id = SId::new();
            assert_eq!(id.len(), 14);
            assert!(id.as_ref().chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
            assert!(seen.insert(id.to_string()));
        }
        let handles: Vec<_> = (0..4).map(|_| std::thread::spawn(|| (0..20_000).map(|_| SId::new().to_string()).collect::<Vec<_>>())).collect();
        for handle in handles {
            for id in handle.join().unwrap() { assert!(seen.insert(id)); }
        }
    }

    #[test]
    fn from_string() {
        let id = SId::from("hellothere");
        assert_eq!(id.to_string(), "hellothere");
        assert_eq!(id.as_ref(), "hellothere");

        let an = SId::from(&id);
        assert_eq!(id.to_string(), an.to_string());
        assert!(id == an);
    }

    #[test]
    fn cloned() {
        let id = SId::new();
        let cl = id.clone();
        assert_eq!(cl, id);

        let an = SId::new();
        assert_ne!(cl, an);
    }

    #[test]
    fn to_bytes() {
        let id = SId::default();
        let by = Bytes::from(id.to_string());
        assert_eq!(id.as_ref(), &by);
    }
    
    #[test]
    fn test_deserialize_new_format() {
        let id = SId::from_str("test_id_123");
        let serialized = bincode::serialize(&id).unwrap();
        let deserialized: SId = bincode::deserialize(&serialized).unwrap();
        assert_eq!(id, deserialized);
    }
    
    #[test]
    fn test_deserialize_old_bytes_format() {
        // Simulate old format: Bytes wrapping a string
        #[derive(Serialize)]
        struct OldSId(Bytes);
        
        let old_id = OldSId(Bytes::from("old_test_id"));
        let serialized = bincode::serialize(&old_id).unwrap();
        
        // Should deserialize into new SId format
        let deserialized: SId = bincode::deserialize(&serialized).unwrap();
        assert_eq!(deserialized.as_str(), "old_test_id");
    }
    
    #[test]
    fn test_roundtrip() {
        let original = SId::from_str("roundtrip_test");
        let serialized = bincode::serialize(&original).unwrap();
        let deserialized: SId = bincode::deserialize(&serialized).unwrap();
        assert_eq!(original, deserialized);
    }
    
    #[test]
    fn test_inline_optimization() {
        let id = SId::new(); // 14 chars
        assert!(id.is_inline());
        
        let serialized = bincode::serialize(&id).unwrap();
        let deserialized: SId = bincode::deserialize(&serialized).unwrap();
        assert!(deserialized.is_inline());
    }

    #[test]
    /// Strings of any length from 1 to 4096 come out that long, in nanoid's alphabet, with no byte used twice: drawn
    /// past the end of the buffer (a refill), and a full 4096 at once from a part-used one.
    fn random_strings_are_their_length_and_never_repeat() {
        let mut seen = std::collections::HashSet::new();
        for len in (1..=40).chain([700, 1000, 4095, 4096]).chain(std::iter::repeat(13).take(1000)) {
            let text = random_string(len);
            assert_eq!(text.len(), len);
            assert!(text.bytes().all(|byte| ID_CHARS.contains(&byte)), "{text}");
            if len >= 13 { assert!(seen.insert(text), "a random string of {len} repeated"); }
        }
        let a = random_bytes::<8>();
        let b = random_bytes::<8>();
        assert_ne!(a, b);
    }
}
