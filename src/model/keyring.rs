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

//! Keyrings: many keys for HTTP requests (`Http::secret`) in one sealed string, opened by any one of several unlock
//! keys.
//!
//! A keyring is a list of keys, each with its name and the hosts it may go to, encrypted with age to the public
//! halves of one or more unlock keys (age post-quantum identities: hybrid ML-KEM-768 + X25519, `AGE-SECRET-KEY-PQ-1...`). Any one of those unlock keys
//! opens it. It's one line of text (`stof-keyring-1:` and base64url), so it fits in an environment variable.
//!
//! The point is to split what opens the keys from where they're kept: the keyring is on a server, and an unlock key
//! is somewhere else (Ex. in a policy document a service sends the server). Neither one alone gives a key, and
//! removing an unlock key from wherever it's kept stops the keyring opening with it. Sealing only needs the unlock
//! keys' public halves (`age1pq1...`), so whoever mints the unlock keys never sees the keys in a keyring, and whoever
//! seals one never needs an unlock key. Adding an unlock key means sealing the keyring again (its recipients are fixed
//! when it's sealed), so seal to a spare or two.
//!
//! Opening a keyring gives its keys to a document as `Http::secret` keys: by the host (`Graph::http_keyring`,
//! `StofDoc.keyring`, `Doc.keyring`), or by the document (`Http::keyring`). Document code gets their names, never the
//! keys. The hosts are sealed in with each key, so a key can't be sent anywhere else without sealing it again.
//!
//! Inside, a keyring is JSON (`{"keyring": 1, "keys": {"openai": {"key": "...", "hosts": ["api.openai.com"]}}}`),
//! read as data only: opening one never runs code.

use std::{collections::BTreeMap, io::{Read, Write}, str::FromStr};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use crate::runtime::Error;

/// The start of a keyring's text: what it is and its version.
pub const KEYRING_PREFIX: &str = "stof-keyring-1:";

/// The version of the JSON inside.
const KEYRING_VERSION: u32 = 1;

/// A key in a keyring: the key, and the hosts it may go to (Ex. `["api.openai.com"]`).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyringEntry {
    pub key: String,
    pub hosts: Vec<String>,
}
impl std::fmt::Debug for KeyringEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyringEntry").field("hosts", &self.hosts).finish_non_exhaustive()
    }
}

/// The JSON inside a keyring.
#[derive(Serialize, Deserialize)]
struct KeyringBody {
    keyring: u32,
    keys: BTreeMap<String, KeyringEntry>,
}

/// Is this a name a key can have (letters, digits, `_`, `-`, `.`)? The same rule as `Http::secret`.
pub(crate) fn key_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// The placeholder for a key (what `Http::secret(name)` and `Keyring::secret(name)` give document code): the key
/// goes in its place when a request is sent.
pub fn secret_placeholder(name: &str) -> String {
    format!("{{{{stof.secret:{name}}}}}")
}

/// Check a keyring's keys: names `Http::secret` takes, a key, and at least one host each (hosts trimmed and lowercased).
fn checked(keys: BTreeMap<String, KeyringEntry>) -> Result<BTreeMap<String, KeyringEntry>, Error> {
    let mut out = BTreeMap::new();
    for (name, entry) in keys {
        if !key_name(&name) {
            return Err(Error::Keyring(format!("'{name}' isn't a key name (letters, digits, '_', '-', and '.')")));
        }
        if entry.key.is_empty() {
            return Err(Error::Keyring(format!("the key '{name}' is empty")));
        }
        let hosts: Vec<String> = entry.hosts.iter().map(|host| host.trim().to_lowercase()).filter(|host| !host.is_empty()).collect();
        if hosts.is_empty() || hosts.len() != entry.hosts.len() {
            return Err(Error::Keyring(format!("the key '{name}' needs the hosts it may go to (Ex. ['api.example.com'])")));
        }
        out.insert(name, KeyringEntry { key: entry.key, hosts });
    }
    if out.is_empty() {
        return Err(Error::Keyring("a keyring needs at least one key".into()));
    }
    Ok(out)
}

/// A new unlock key: an age post-quantum identity (`AGE-SECRET-KEY-PQ-1...`). Keep it secret; seal keyrings to
/// `unlock_public(key)`.
pub fn unlock_key() -> String {
    use age::secrecy::ExposeSecret;
    age::pq::Identity::generate().to_string().expose_secret().to_string()
}

/// The public half (`age1pq1...`) of an unlock key: what a keyring is sealed to.
pub fn unlock_public(unlock: &str) -> Result<String, Error> {
    let identity = age::pq::Identity::from_str(unlock.trim()).map_err(|_| Error::Keyring("not an unlock key (AGE-SECRET-KEY-PQ-1...)".into()))?;
    Ok(identity.to_public().to_string())
}

/// Seal keys into a keyring that any one of these unlock keys opens: `recipients` are their public halves
/// (`age1pq1...`, from `unlock_public`).
pub fn seal_keyring(recipients: &[impl AsRef<str>], keys: BTreeMap<String, KeyringEntry>) -> Result<String, Error> {
    let mut parsed = Vec::new();
    for recipient in recipients {
        let recipient = recipient.as_ref().trim();
        parsed.push(age::pq::Recipient::from_str(recipient).map_err(|_| Error::Keyring(format!("'{recipient}' isn't an unlock key's public half (age1pq1...)")))?);
    }
    if parsed.is_empty() {
        return Err(Error::Keyring("a keyring needs at least one unlock key to seal it to".into()));
    }
    let body = serde_json::to_vec(&KeyringBody { keyring: KEYRING_VERSION, keys: checked(keys)? }).map_err(|error| Error::Keyring(error.to_string()))?;
    let encryptor = age::Encryptor::with_recipients(parsed.iter().map(|recipient| recipient as &dyn age::Recipient))
        .map_err(|error| Error::Keyring(error.to_string()))?;
    let mut encrypted = Vec::new();
    let mut writer = encryptor.wrap_output(&mut encrypted).map_err(|error| Error::Keyring(error.to_string()))?;
    writer.write_all(&body).map_err(|error| Error::Keyring(error.to_string()))?;
    writer.finish().map_err(|error| Error::Keyring(error.to_string()))?;
    Ok(format!("{KEYRING_PREFIX}{}", URL_SAFE_NO_PAD.encode(encrypted)))
}

/// Open a keyring with any one of these unlock keys (`AGE-SECRET-KEY-PQ-1...`): its keys, by name. An error when it isn't
/// a keyring, or none of the unlock keys opens it.
pub fn open_keyring(keyring: &str, unlock: &[impl AsRef<str>]) -> Result<BTreeMap<String, KeyringEntry>, Error> {
    let Some(encoded) = keyring.trim().strip_prefix(KEYRING_PREFIX) else {
        return Err(Error::Keyring(format!("not a keyring (it starts with '{KEYRING_PREFIX}')")));
    };
    let encrypted = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| Error::Keyring("not a keyring (bad base64)".into()))?;
    let mut identities = Vec::new();
    for key in unlock {
        // a value that isn't an unlock key opens nothing, like one that's for another keyring
        if let Ok(identity) = age::pq::Identity::from_str(key.as_ref().trim()) {
            identities.push(identity);
        }
    }
    if identities.is_empty() {
        return Err(Error::Keyring("no unlock key (AGE-SECRET-KEY-PQ-1...) to open the keyring with".into()));
    }
    let decryptor = age::Decryptor::new(encrypted.as_slice()).map_err(|_| Error::Keyring("not a keyring (not age encrypted)".into()))?;
    let mut reader = decryptor.decrypt(identities.iter().map(|identity| identity as &dyn age::Identity))
        .map_err(|_| Error::Keyring("none of the unlock keys opens this keyring".into()))?;
    let mut body = Vec::new();
    reader.read_to_end(&mut body).map_err(|error| Error::Keyring(format!("the keyring is damaged ({error})")))?;
    let body: KeyringBody = serde_json::from_slice(&body).map_err(|_| Error::Keyring("the keyring's contents aren't a keyring".into()))?;
    if body.keyring != KEYRING_VERSION {
        return Err(Error::Keyring(format!("keyring version {} isn't supported by this version of Stof", body.keyring)));
    }
    checked(body.keys)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> BTreeMap<String, KeyringEntry> {
        let mut keys = BTreeMap::new();
        keys.insert("openai".to_string(), KeyringEntry { key: "sk-openai".into(), hosts: vec![" API.openai.com".into()] });
        keys.insert("anthropic".to_string(), KeyringEntry { key: "sk-ant".into(), hosts: vec!["api.anthropic.com".into()] });
        keys
    }

    #[test]
    fn any_one_unlock_key_opens_it() {
        let (a, b, other) = (unlock_key(), unlock_key(), unlock_key());
        let keyring = seal_keyring(&[unlock_public(&a).unwrap(), unlock_public(&b).unwrap()], keys()).unwrap();
        assert!(keyring.starts_with(KEYRING_PREFIX));
        assert!(!keyring.contains("sk-openai"));
        for unlock in [vec![a.clone()], vec![b.clone()], vec![other.clone(), b.clone()], vec!["junk".to_string(), a.clone()]] {
            let opened = open_keyring(&keyring, &unlock).unwrap();
            assert_eq!(opened["openai"].key, "sk-openai");
            assert_eq!(opened["openai"].hosts, vec!["api.openai.com".to_string()]);
            assert_eq!(opened["anthropic"].key, "sk-ant");
        }
        let refused = open_keyring(&keyring, &[other]).unwrap_err();
        assert_eq!(refused, Error::Keyring("none of the unlock keys opens this keyring".into()));
    }

    #[test]
    fn checks_what_it_seals() {
        let public = unlock_public(&unlock_key()).unwrap();
        let mut no_hosts = BTreeMap::new();
        no_hosts.insert("a".to_string(), KeyringEntry { key: "k".into(), hosts: vec![] });
        assert!(seal_keyring(&[&public], no_hosts).is_err());
        let mut bad_name = BTreeMap::new();
        bad_name.insert("a b".to_string(), KeyringEntry { key: "k".into(), hosts: vec!["x.com".into()] });
        assert!(seal_keyring(&[&public], bad_name).is_err());
        assert!(seal_keyring(&[] as &[&str], keys()).is_err());
        assert!(seal_keyring(&["age1nope"], keys()).is_err());
        assert!(open_keyring("sk-not-a-keyring", &[unlock_key()]).is_err());
    }
}
