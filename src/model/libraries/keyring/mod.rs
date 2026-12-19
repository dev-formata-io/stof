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

//! Keyrings (`Keyring`): many keys for HTTP requests (`Http::secret`) in one sealed string, opened by any one of
//! several unlock keys. Make unlock keys (`Keyring::generate`), seal keys to their public halves (`Keyring::seal`),
//! and give a document a keyring's keys (`Keyring::open`). See `model::keyring` (hosts have the same: `Graph::
//! http_keyring`, `StofDoc.keyring`, `Doc.keyring`).

use std::{collections::BTreeMap, sync::Arc};
use crate::runtime::Item;
use arcstr::{literal, ArcStr};
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, LibFunc, Param, json::export::json_value, keyring::{self, KeyringEntry}}, runtime::{Error, Type, Val, Variable, instruction::{Instruction, Instructions}, proc::ProcEnv}};


/// Library name.
pub const KEYRING_LIB: ArcStr = literal!("Keyring");

lazy_static! {
    static ref GENERATE: Arc<dyn Instruction> = Arc::new(KeyringIns::Generate);
    static ref PUBLIC: Arc<dyn Instruction> = Arc::new(KeyringIns::Public);
    static ref SEAL: Arc<dyn Instruction> = Arc::new(KeyringIns::Seal);
    static ref OPEN: Arc<dyn Instruction> = Arc::new(KeyringIns::Open);
    static ref SECRET: Arc<dyn Instruction> = Arc::new(KeyringIns::Secret);
}


/// Add the keyring library to a graph.
pub fn insert_keyring_lib(graph: &mut Graph) {
    graph.insert_libfunc(LibFunc {
        library: KEYRING_LIB.clone(),
        name: "generate".into(),
        is_async: false,
        docs: r#"# Keyring::generate() -> str
A new unlock key (`AGE-SECRET-KEY-PQ-1...`, an age post-quantum identity: hybrid ML-KEM-768 and X25519). Keep it where the keyring isn't (Ex. a policy a service sends the server), and seal keyrings to its public half (`Keyring::public`).
```rust
const unlock = Keyring::generate();
const public = Keyring::public(unlock); // age1pq1...
```
"#.into(),
        params: crate::params![],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(GENERATE.clone());
            Ok(instructions)
        })
    });

    graph.insert_libfunc(LibFunc {
        library: KEYRING_LIB.clone(),
        name: "public".into(),
        is_async: false,
        docs: r#"# Keyring::public(unlock: str) -> str
The public half (`age1pq1...`) of an unlock key: what `Keyring::seal` seals to. It can't open anything, so it can be shared (Ex. with whoever seals the keyring).
"#.into(),
        params: crate::params![
            Param { name: "unlock".into(), param_type: Type::Str, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(PUBLIC.clone());
            Ok(instructions)
        })
    });

    graph.insert_libfunc(LibFunc {
        library: KEYRING_LIB.clone(),
        name: "seal".into(),
        is_async: false,
        docs: r#"# Keyring::seal(recipients: str | list, keys: obj | map) -> str
Seal keys into a keyring that any one of the unlock keys opens: `recipients` are their public halves (`age1pq1...`, from `Keyring::public`), and `keys` has each key by its name, with the hosts it may go to (a map, `{ 'openai': { 'key': 'sk-...', 'hosts': ['api.openai.com'] } }`, or an object). The keyring is one line of text (`stof-keyring-1:...`), so it fits in an environment variable. Its hosts are sealed in: a key can't be sent anywhere else without sealing it again. Adding an unlock key later means sealing again, so seal to a spare.

Seal where the keys already are (Ex. on your own machine), so they never pass through anywhere else: only the public halves need to come from whoever keeps the unlock keys.
```rust
const unlock = Keyring::generate();
const keyring = Keyring::seal([Keyring::public(unlock)], {
    'openai': { 'key': env('OPENAI_API_KEY'), 'hosts': ['api.openai.com'] },
    'anthropic': { 'key': env('ANTHROPIC_API_KEY'), 'hosts': ['api.anthropic.com'] },
});
```
"#.into(),
        params: crate::params![
            Param { name: "recipients".into(), param_type: Type::Void, default: None },
            Param { name: "keys".into(), param_type: Type::Void, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(SEAL.clone());
            Ok(instructions)
        })
    });

    graph.insert_libfunc(LibFunc {
        library: KEYRING_LIB.clone(),
        name: "open".into(),
        is_async: false,
        docs: r#"# Keyring::open(keyring: str, unlock: str | list) -> list
Open a keyring with any one of the unlock keys, and give the document its keys for HTTP requests (as `Http::secret(name, key, hosts)` does): code uses them with `Keyring::secret(name)` (or `Http::secret(name)`), for their own hosts only. Returns the keys' names; the keys themselves are never values. A key the host gave with the same name wins. An error when none of the unlock keys opens it (Ex. the one it was sealed to was removed). A confined sealed part can't open keyrings.
```rust
Keyring::open(env('STOF_KEYRING'), self.unlock_keys); // ['anthropic', 'openai']
const resp = await Http::fetch('https://api.openai.com/v1/models', bearer = Keyring::secret('openai'));
```
"#.into(),
        params: crate::params![
            Param { name: "keyring".into(), param_type: Type::Str, default: None },
            Param { name: "unlock".into(), param_type: Type::Void, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(OPEN.clone());
            Ok(instructions)
        })
    });

    graph.insert_libfunc(LibFunc {
        library: KEYRING_LIB.clone(),
        name: "secret".into(),
        is_async: false,
        docs: r#"# Keyring::secret(name: str) -> str
The placeholder for a key a keyring gave (the same as `Http::secret(name)`), to use in a request's headers or `bearer`. When the request is sent, the key goes in its place, for its own hosts only.
```rust
Keyring::open(env('STOF_KEYRING'), self.unlock_keys);
const resp = await Http::fetch('https://api.openai.com/v1/models', bearer = Keyring::secret('openai'));
```
"#.into(),
        params: crate::params![
            Param { name: "name".into(), param_type: Type::Str, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(SECRET.clone());
            Ok(instructions)
        })
    });
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Keyring instructions.
pub enum KeyringIns {
    /// () -> str (an unlock key).
    Generate,
    /// (unlock) -> str (its public half).
    Public,
    /// (recipients, keys) -> str (a keyring).
    Seal,
    /// (keyring, unlock) -> list (the names of the keys it gave).
    Open,
    /// (name) -> str (the key's placeholder, as Http::secret(name) gives).
    Secret,
}
#[typetag::serde(name = "KeyringIns")]
impl Instruction for KeyringIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        let mut pop = || env.stack.pop().map(|var| var.get()).unwrap_or(Val::Null);
        let res = match self {
            Self::Generate => Val::Str(keyring::unlock_key().into()),
            Self::Public => {
                let Val::Str(unlock) = pop() else { return Err(Error::Keyring("Keyring::public needs an unlock key (a string)".into())) };
                Val::Str(keyring::unlock_public(&unlock)?.into())
            },
            Self::Seal => {
                let keys = pop();
                let recipients = strings(pop(), "Keyring::seal", "the unlock keys' public halves")?;
                let keys: BTreeMap<String, KeyringEntry> = match &keys {
                    Val::Obj(_) | Val::Map(_) => serde_json::from_value(json_value(graph, keys))
                        .map_err(|_| Error::Keyring("Keyring::seal needs each key as { key: str, hosts: list } (Ex. { 'openai': { 'key': 'sk-...', 'hosts': ['api.openai.com'] } })".into()))?,
                    _ => return Err(Error::Keyring("Keyring::seal needs the keys as an object or map, by name".into())),
                };
                Val::Str(keyring::seal_keyring(&recipients, keys)?.into())
            },
            Self::Secret => {
                let Val::Str(name) = pop() else { return Err(Error::Keyring("Keyring::secret needs the key's name (a string)".into())) };
                if !keyring::key_name(&name) {
                    return Err(Error::Keyring(format!("'{name}' isn't a key name (letters, digits, '_', '-', and '.')")));
                }
                Val::Str(keyring::secret_placeholder(&name).into())
            },
            Self::Open => {
                let unlock = strings(pop(), "Keyring::open", "the unlock keys")?;
                let Val::Str(sealed) = pop() else { return Err(Error::Keyring("Keyring::open needs the keyring (a string)".into())) };
                if !graph.confined.is_empty() {
                    return Err(Error::Keyring("a confined sealed part can't open keyrings".into()));
                }
                let keys = keyring::open_keyring(&sealed, &unlock)?;
                let mut names = imbl::Vector::new();
                for (name, entry) in keys {
                    graph.http_document_secret(&name, &entry.key, &entry.hosts)?;
                    names.push_back(Item::new(Val::Str(name.into())));
                }
                Val::List(Box::new(names))
            },
        };
        env.stack.push(Variable::val(res));
        Ok(None)
    }
}

/// A string, or a list of strings.
fn strings(val: Val, func: &str, what: &str) -> Result<Vec<String>, Error> {
    match val {
        Val::Str(one) => Ok(vec![one.to_string()]),
        Val::List(items) => items.iter().map(|item| match &*item.read() {
            Val::Str(one) => Ok(one.to_string()),
            _ => Err(Error::Keyring(format!("{func} needs {what} as strings"))),
        }).collect(),
        _ => Err(Error::Keyring(format!("{func} needs {what}: a string, or a list of them"))),
    }
}


#[cfg(test)]
mod tests {
    use crate::{model::{Graph, Profile, keyring}, runtime::Val};

    fn run(graph: &mut Graph, src: &str) -> Val {
        graph.parse_stof_src(src, None, Profile::default()).unwrap();
        let name = src.split("fn ").nth(1).and_then(|rest| rest.split('(').next()).unwrap().trim().to_string();
        graph.call(&name, None, vec![]).unwrap()
    }

    fn sealed(unlock: &str) -> String {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("openai".to_string(), keyring::KeyringEntry { key: "sk-openai".into(), hosts: vec!["api.openai.com".into()] });
        keys.insert("anthropic".to_string(), keyring::KeyringEntry { key: "sk-ant".into(), hosts: vec!["api.anthropic.com".into()] });
        keyring::seal_keyring(&[keyring::unlock_public(unlock).unwrap()], keys).unwrap()
    }

    fn key(graph: &Graph, name: &str) -> (String, Vec<String>, bool) {
        let secret = graph.http_secrets.as_ref().unwrap().get(name).unwrap();
        (secret.key.clone(), secret.hosts.iter().cloned().collect(), secret.document)
    }

    #[test]
    fn document_seals_and_opens() {
        let mut graph = Graph::default();
        let res = run(&mut graph, r#"
            fn both() -> str {
                const unlock = Keyring::generate();
                const spare = Keyring::generate();
                const keyring = Keyring::seal([Keyring::public(spare), Keyring::public(unlock)], {
                    'openai': { 'key': 'sk-openai', 'hosts': ['api.openai.com'] },
                    'anthropic': { 'key': 'sk-ant', 'hosts': ['api.anthropic.com'] },
                });
                assert(keyring.starts_with('stof-keyring-1:'));
                assert_not(keyring.contains('sk-openai'));
                assert_eq(Keyring::secret('openai'), '{{stof.secret:openai}}'); // what Http::secret('openai') gives
                Keyring::open(keyring, ['not an unlock key', unlock]).join(',')
            }
        "#);
        assert_eq!(res, Val::from("anthropic,openai"));
        assert_eq!(key(&graph, "openai"), ("sk-openai".to_string(), vec!["api.openai.com".to_string()], true));
        assert_eq!(key(&graph, "anthropic").0, "sk-ant");
    }

    #[test]
    fn wrong_unlock_key_opens_nothing() {
        let mut graph = Graph::default();
        let keyring = sealed(&keyring::unlock_key());
        let res = run(&mut graph, &format!(r#"
            fn wrong() -> str {{
                try {{ Keyring::open('{keyring}', Keyring::generate()); 'opened' }}
                catch (e, message) {{ message }}
            }}
        "#)).to_string();
        assert!(res.contains("none of the unlock keys opens this keyring"), "{res}");
        assert!(graph.http_secrets.is_none(), "no key");
    }

    #[test]
    fn host_keys_win() {
        let unlock = keyring::unlock_key();
        let keyring = sealed(&unlock);

        // a host's key isn't replaced by a document's keyring
        let mut graph = Graph::default();
        graph.http_secret("openai", "sk-host", ["api.openai.com"]);
        run(&mut graph, &format!(r#"fn open() {{ Keyring::open('{keyring}', '{unlock}'); }}"#));
        assert_eq!(key(&graph, "openai"), ("sk-host".to_string(), vec!["api.openai.com".to_string()], false));
        assert_eq!(key(&graph, "anthropic"), ("sk-ant".to_string(), vec!["api.anthropic.com".to_string()], true));

        // the host's keyring gives host keys, replacing the document's
        assert_eq!(graph.http_keyring(&keyring, &[&unlock]).unwrap(), vec!["anthropic".to_string(), "openai".to_string()]);
        assert_eq!(key(&graph, "openai"), ("sk-openai".to_string(), vec!["api.openai.com".to_string()], false));
        assert_eq!(key(&graph, "anthropic").2, false);
        assert!(graph.http_keyring(&keyring, &[keyring::unlock_key()]).is_err());
    }

    #[test]
    fn confined_part_cant_open_keyrings() {
        let unlock = keyring::unlock_key();
        let keyring = sealed(&unlock);
        let mut graph = Graph::default();
        let res = run(&mut graph, &format!(r#"
            fn confined() -> str {{
                seal(self.plugin, hosts = ['api.openai.com'], libs = ['Keyring']);
                self.plugin.give()
            }}
            plugin: {{
                fn give() -> str {{
                    try {{ Keyring::open('{keyring}', '{unlock}'); 'opened' }}
                    catch (e, message) {{ message }}
                }}
            }}
        "#)).to_string();
        assert!(res.contains("a confined sealed part can't open keyrings"), "{res}");
        assert!(graph.http_secrets.is_none(), "no key");
    }
}
