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

use std::{fmt::Debug, ops::Deref, str::FromStr, sync::Arc};
use age::secrecy::{ExposeSecret, SecretString};
use arcstr::{literal, ArcStr};
use imbl::vector;
use serde::{Deserialize, Serialize};
use crate::{model::{Field, Graph, LibFunc, Param, Profile, SELF_STR_KEYWORD, SId, SPath, SUPER_STR_KEYWORD, StofData}, runtime::{Error, Type, Val, Variable, instruction::{Instruction, Instructions}, instructions::Base, proc::ProcEnv}};


/// Library name.
pub(self) const AGE_LIB: ArcStr = literal!("Age");
pub fn insert_age_encrypt_library(graph: &mut Graph) {
    // Age.parse(age: Data<Age>, bin: blob, context: obj = self, format: str = "stof", profile: str = "prod") -> bool
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "parse".into(),
        is_async: false,
        docs: r#"# Age::parse(age: Data<Age> | str, bin: blob, context: obj = self, format: str = "stof") -> bool
Decrypt an age-encrypted blob and parse it into `context` (like `Std::parse`), with the identity it was encrypted to: a `Data<Age>` from `Age::generate`, or the secret key as a string (`AGE-SECRET-KEY-PQ-1...`, or a classic `AGE-SECRET-KEY-1...`; Ex. passed in by the host). False when the blob wasn't encrypted to this identity.
```rust
const me = Age::generate();
const blob = Age::blobify(Age::public(me), 'json', self.message);
assert(Age::parse(me, blob, self.received, 'json'));
```
"#.into(),
        params: crate::params![
            Param { name: "age".into(), param_type: Type::Void, default: None, },
            Param { name: "bin".into(), param_type: Type::Blob, default: None, },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "profile".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Str("prod".into())))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::Parse));
            Ok(instructions)
        })
    });

    // Age.pass_parse(passphrase: str, bin: blob, context: obj = self, format: str = "stof", profile: str = "prod") -> bool
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "pass_parse".into(),
        is_async: false,
        docs: r#"# Age::pass_parse(passphrase: str, bin: blob, context: obj = self, format: str = "stof") -> bool
Parse an age-encrypted binary with a passphrase. Similar to Std.parse, but requires a passphrase for decryption.
"#.into(),
        params: crate::params![
            Param { name: "passphrase".into(), param_type: Type::Str, default: None, },
            Param { name: "bin".into(), param_type: Type::Blob, default: None, },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "profile".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Str("prod".into())))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::PassphraseParse));
            Ok(instructions)
        })
    });

    // Age.blobify(recipients: str | list | Data<Age>, format: str = 'stof', context?: obj) -> blob
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "blobify".into(),
        is_async: false,
        docs: r#"# Age::blobify(recipients: str | list | Data<Age>, format: str = 'stof', context?: obj) -> blob
Export `context` (like `Std::blobify`) encrypted to one or more recipients: their public keys (`age1pq1...`, from `Age::public`, or classic `age1...` keys), or identities (`Data<Age>`). Post-quantum and classic keys can't be mixed in one blob. Only a recipient's secret key can open it (`Age::parse`). To also prove who sent it, sign the blob (`Key::sign`).
"#.into(),
        params: crate::params![
            Param { name: "recipients".into(), param_type: Type::Union(vector![Type::Str, Type::List, Type::Data(AGE_LIB.clone())]), default: None, },
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::Blobify));
            Ok(instructions)
        })
    });

    // Age.pass_blobify(passphrase: str, format: str = 'stof', context?: obj) -> blob
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "pass_blobify".into(),
        is_async: false,
        docs: r#"# Age::pass_blobify(passphrase: str, format: str = 'stof', context?: obj) -> blob
Export `context` (like `Std::blobify`) encrypted with a passphrase. Only the same passphrase opens it (`Age::pass_parse`). A way to keep secrets (Ex. a signing key) in a document at rest.
"#.into(),
        params: crate::params![
            Param { name: "passphrase".into(), param_type: Type::Str, default: None, },
            Param { name: "format".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))), },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::PassphraseBlobify));
            Ok(instructions)
        })
    });

    // Age.generate(context: obj = self) -> Data<Age>
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "generate".into(),
        is_async: false,
        docs: r#"# Age::generate(context: obj = self) -> Data<Age>
A new Age identity (an encryption key pair), kept on `context` as `Data<Age>`. It's post-quantum (hybrid ML-KEM-768 and X25519, with a public key of about 2KB); classic X25519 keys from before still work everywhere an identity or public key is taken. Its secret never prints, but it is part of the object (a BSTF export of the object carries it). Share `Age::public(identity)`. Encryption keys are separate from signing keys (`Key`).
"#.into(),
        params: crate::params![
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))), },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::Generate));
            Ok(instructions)
        })
    });

    // Age.public(age: Data<Age>) -> str
    graph.insert_libfunc(LibFunc {
        library: AGE_LIB.clone(),
        name: "public".into(),
        is_async: false,
        docs: r#"# Age::public(age: Data<Age> | str) -> str
The public key (`age1pq1...`, or `age1...` for a classic key) for an identity (`Data<Age>`, or its secret key as a string). Anyone can encrypt to it (`Age::blobify`); only the identity can decrypt.
"#.into(),
        params: crate::params![
            Param { name: "age".into(), param_type: Type::Void, default: None, },
        ],
        unbounded_args: false,
        return_type: None,
        args_to_symbol_table: false,
        func: Arc::new(|_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(AgeIns::PubKey));
            Ok(instructions)
        })
    });
}


/// An Age key pair: post-quantum (`AGE-SECRET-KEY-PQ-1...`, hybrid ML-KEM-768 and X25519, what `Age::generate` makes),
/// or classic X25519 (`AGE-SECRET-KEY-1...`), which documents and hosts may still hold and use.
#[derive(Clone)]
pub enum AgeKey {
    Pq(age::pq::Identity),
    Classic(age::x25519::Identity),
}
impl AgeKey {
    /// A new post-quantum key pair.
    pub fn generate() -> Self {
        Self::Pq(age::pq::Identity::generate())
    }

    /// A key pair from its secret key (either kind).
    pub fn from_secret(secret: &str) -> Option<Self> {
        let secret = secret.trim();
        if let Ok(identity) = age::pq::Identity::from_str(secret) {
            return Some(Self::Pq(identity));
        }
        age::x25519::Identity::from_str(secret).ok().map(Self::Classic)
    }

    /// The secret key (keep it secret).
    pub fn secret(&self) -> String {
        match self {
            Self::Pq(identity) => identity.to_string().expose_secret().to_string(),
            Self::Classic(identity) => identity.to_string().expose_secret().to_string(),
        }
    }

    /// The public key (`age1pq1...` or `age1...`).
    pub fn public(&self) -> String {
        match self {
            Self::Pq(identity) => identity.to_public().to_string(),
            Self::Classic(identity) => identity.to_public().to_string(),
        }
    }

    /// What encrypts to this key pair.
    pub fn recipient(&self) -> Box<dyn age::Recipient> {
        match self {
            Self::Pq(identity) => Box::new(identity.to_public()),
            #[allow(deprecated)] // classic keys still encrypt, for readers that only have them
            Self::Classic(identity) => Box::new(identity.to_public()),
        }
    }

    /// What decrypts for this key pair.
    pub fn identity(&self) -> &dyn age::Identity {
        match self {
            Self::Pq(identity) => identity,
            Self::Classic(identity) => identity,
        }
    }
}

/// A recipient from a public key: post-quantum (`age1pq1...`) or classic (`age1...`).
fn age_recipient(public: &str) -> Result<Box<dyn age::Recipient>, Error> {
    let public = public.trim();
    if let Ok(recipient) = age::pq::Recipient::from_str(public) {
        return Ok(Box::new(recipient));
    }
    #[allow(deprecated)] // classic keys still encrypt, for readers that only have them
    let classic = age::x25519::Recipient::from_str(public);
    match classic {
        Ok(recipient) => Ok(Box::new(recipient)),
        Err(_) => Err(Error::StdBlobify(format!("invalid age public key '{public}' (age1pq1... or age1...)"))),
    }
}

/// An Age identity from a value: a `Data<Age>`, or the secret key as a string (`AGE-SECRET-KEY-PQ-1...` or
/// `AGE-SECRET-KEY-1...`).
fn age_identity(graph: &Graph, var: &Variable) -> Result<Option<AgeKey>, Error> {
    if let Val::Str(secret) = &*var.read() {
        return AgeKey::from_secret(secret).map(Some)
            .ok_or_else(|| Error::Custom("an Age secret key is a string that starts with AGE-SECRET-KEY-PQ-1 or AGE-SECRET-KEY-1 (or a Data<Age> from Age::generate)".into()));
    }
    let Some(dref) = var.try_data_or_func() else { return Ok(None) };
    Ok(graph.get_stof_data::<AgeIdentity>(&dref).map(|identity| identity.id.clone()))
}

#[derive(Clone, Serialize, Deserialize)]
/// Age identity data.
pub struct AgeIdentity {
    #[serde(deserialize_with = "deserialize_identity")]
    #[serde(serialize_with = "serialize_identity")]
    pub id: AgeKey,
}
// stored as the secret key's text, so documents saved with classic identities (before post-quantum ones) still load
fn serialize_identity<S>(identity: &AgeKey, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer {
    identity.secret().serialize(serializer)
}
fn deserialize_identity<'de, D>(deserializer: D) -> Result<AgeKey, D::Error>
    where
        D: serde::Deserializer<'de> {
    let secret: String = Deserialize::deserialize(deserializer)?;
    AgeKey::from_secret(&secret).ok_or_else(|| serde::de::Error::custom("not an age secret key"))
}

impl Debug for AgeIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AgeIdentity[REDACTED]")
    }
}

#[typetag::serde(name = "Age")] // also the libname (Data<Age>)!
impl StofData for AgeIdentity {}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Age instructions.
pub enum AgeIns {
    /// Parse an age encrypted binary (graph.age_decrypt_import) with an identity.
    Parse,
    /// Passphrase parse (parse, but with a passphrase).
    PassphraseParse,
    /// Passphrase encrypt (blobify, but with a passphrase).
    PassphraseBlobify,
    /// Export an age encrypted binary to a set of identities (public keys).
    Blobify,
    /// Generate a new pub/priv identity in the graph.
    Generate,
    /// Get the public key of an identity to share with others.
    PubKey,
}
#[typetag::serde(name = "AgeIns")]
impl Instruction for AgeIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            Self::Parse => {
                // Age.parse(age_identity: Data<Age>, bin: blob, context: obj = self, format: str = "stof", profile: str = "prod") -> bool
                if let Some(profile_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        if let Some(context_var) = env.stack.pop() {
                            if let Some(encrypted_bin_var) = env.stack.pop() {
                                if let Some(age_data_var) = env.stack.pop() {
                                    {
                                        let id = age_identity(graph, &age_data_var)?;
                                        if let Some(id) = id {
                                            let mut context = env.self_ptr();
                                            match context_var.read().deref() {
                                                Val::Str(path) => {
                                                    let mut ctx = None;
                                                    if path.starts_with(SELF_STR_KEYWORD.as_str()) || path.starts_with(SUPER_STR_KEYWORD.as_str()) {
                                                        ctx = Some(env.self_ptr());
                                                    }
                                                    if let Some(field_ref) = Field::field_from_path(graph, path.as_str(), ctx.clone()) {
                                                        if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                                                            if let Some(obj) = field.value.try_obj() {
                                                                context = obj;
                                                            } else {
                                                                // Context was not an object
                                                                env.stack.push(Variable::val(Val::Bool(false)));
                                                                return Ok(None);
                                                            }
                                                        }
                                                    } else if let Some(node) = SPath::node(&graph, path.as_str(), ctx) {
                                                        context = node;
                                                    } else {
                                                        // context given, but not found (return false)
                                                        env.stack.push(Variable::val(Val::Bool(false)));
                                                        return Ok(None);
                                                    }
                                                },
                                                Val::Obj(nref) => {
                                                    context = nref.clone();
                                                },
                                                _ => {}
                                            }
                                            
                                            let mut format = "stof".to_string();
                                            match format_var.read().deref() {
                                                Val::Str(fmt) => {
                                                    format = fmt.to_string();
                                                },
                                                Val::Void |
                                                Val::Null => {}, // keep as stof
                                                _ => {
                                                    return Err(Error::StdParse("format must be a string content type or stof format identifier".to_string()));
                                                }
                                            }

                                            let profile = match profile_var.read().to_string().as_str() {
                                                "test" => Profile::test(),
                                                "prod" => Profile::prod(),
                                                "prod_docs" => Profile::docs(false),
                                                "untrusted" => Profile::untrusted(),
                                                "docs" => Profile::docs(true),
                                                _ => Profile::default(),
                                            };

                                            match encrypted_bin_var.read().deref() {
                                                Val::Blob(bytes) => {
                                                    if let Err(error) = graph.age_decrypt_import(&format, bytes.clone(), Some(context), id.identity(), Some(profile)) {
                                                        if error == Error::AgeNoMatchingKeys {
                                                            env.stack.push(Variable::val(Val::Bool(false)));
                                                        } else {
                                                            return Err(error);
                                                        }
                                                    } else {
                                                        env.stack.push(Variable::val(Val::Bool(true)));
                                                    }
                                                    return Ok(None);
                                                },
                                                _ => {
                                                    return Err(Error::StdParse("age parse source data must be a blob".to_string()));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                return Err(Error::Custom("AgeParseError".into()));
            },
            Self::PassphraseParse => {
                // Age.pass_parse(passphrase: str, bin: blob, context: obj = self, format: str = "stof", profile: str = "prod") -> bool
                if let Some(profile_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        if let Some(context_var) = env.stack.pop() {
                            if let Some(encrypted_bin_var) = env.stack.pop() {
                                if let Some(pass_var) = env.stack.pop() {
                                    let mut context = env.self_ptr();
                                    match context_var.read().deref() {
                                        Val::Str(path) => {
                                            let mut ctx = None;
                                            if path.starts_with(SELF_STR_KEYWORD.as_str()) || path.starts_with(SUPER_STR_KEYWORD.as_str()) {
                                                ctx = Some(env.self_ptr());
                                            }
                                            if let Some(field_ref) = Field::field_from_path(graph, path.as_str(), ctx.clone()) {
                                                if let Some(field) = graph.get_stof_data::<Field>(&field_ref) {
                                                    if let Some(obj) = field.value.try_obj() {
                                                        context = obj;
                                                    } else {
                                                        // Context was not an object
                                                        env.stack.push(Variable::val(Val::Bool(false)));
                                                        return Ok(None);
                                                    }
                                                }
                                            } else if let Some(node) = SPath::node(&graph, path.as_str(), ctx) {
                                                context = node;
                                            } else {
                                                // context given, but not found (return false)
                                                env.stack.push(Variable::val(Val::Bool(false)));
                                                return Ok(None);
                                            }
                                        },
                                        Val::Obj(nref) => {
                                            context = nref.clone();
                                        },
                                        _ => {}
                                    }
                                    
                                    let mut format = "stof".to_string();
                                    match format_var.read().deref() {
                                        Val::Str(fmt) => {
                                            format = fmt.to_string();
                                        },
                                        Val::Void |
                                        Val::Null => {}, // keep as stof
                                        _ => {
                                            return Err(Error::StdParse("format must be a string content type or stof format identifier".to_string()));
                                        }
                                    }

                                    let profile = match profile_var.read().to_string().as_str() {
                                        "test" => Profile::test(),
                                        "prod" => Profile::prod(),
                                        "prod_docs" => Profile::docs(false),
                                        "untrusted" => Profile::untrusted(),
                                        "docs" => Profile::docs(true),
                                        _ => Profile::default(),
                                    };

                                    let passphrase = pass_var.read().to_string();
                                    match encrypted_bin_var.read().deref() {
                                        Val::Blob(bytes) => {
                                            let passphrase = SecretString::from(passphrase);
                                            let identity = age::scrypt::Identity::new(passphrase);
                                            if let Err(error) = graph.age_decrypt_import(&format, bytes.clone(), Some(context), &identity, Some(profile)) {
                                                if error == Error::AgeNoMatchingKeys {
                                                    env.stack.push(Variable::val(Val::Bool(false)));
                                                } else {
                                                    return Err(error);
                                                }
                                            } else {
                                                env.stack.push(Variable::val(Val::Bool(true)));
                                            }
                                            return Ok(None);
                                        },
                                        _ => {
                                            return Err(Error::StdParse("age parse source data must be a blob".to_string()));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                return Err(Error::Custom("AgePassphraseParseError".into()));
            },
            Self::Blobify => {
                // Age.blobify(recipients: str | list | Data<Age>, format: str = 'stof', context?: obj) -> blob
                if let Some(context_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        if let Some(recipients_var) = env.stack.pop() {
                            let mut format = "stof".to_string();
                            match format_var.read().deref() {
                                Val::Str(fmt) => {
                                    format = fmt.to_string();
                                },
                                Val::Void |
                                Val::Null => {},
                                _ => {
                                    return Err(Error::StdBlobify("format must be a string content type or format identifier and must be made available to the graph explicitely by each runtime".to_string()))
                                }
                            }

                            let mut ctx = None;
                            match context_var.read().deref() {
                                Val::Obj(nref) => {
                                    ctx = Some(nref.clone());
                                },
                                Val::Void |
                                Val::Null => {},
                                _ => {
                                    return Err(Error::StdBlobify("context must be an object".to_string()));
                                },
                            }

                            let mut recipients = vec![];
                            match recipients_var.read().deref() {
                                Val::Str(pubkey) => {
                                    recipients.push(age_recipient(pubkey.as_str())?);
                                },
                                Val::Data(dref) => {
                                    if let Some(identity) = graph.get_stof_data::<AgeIdentity>(dref) {
                                        recipients.push(identity.id.recipient());
                                    }
                                },
                                Val::List(vals) => {
                                    for val in vals.iter() {
                                        match val.read().deref() {
                                            Val::Str(pubkey) => {
                                                recipients.push(age_recipient(pubkey.as_str())?);
                                            },
                                            Val::Data(dref) => {
                                                if let Some(identity) = graph.get_stof_data::<AgeIdentity>(&dref) {
                                                    recipients.push(identity.id.recipient());
                                                }
                                            },
                                            _ => {}
                                        }
                                    }
                                },
                                _ => {}
                            }
                            if recipients.len() < 1 {
                                return Err(Error::Custom("age blobify empty recipients".into()));
                            }

                            let iter = recipients.iter().map(|r| r.as_ref());
                            let bytes = graph.age_encrypt_export(&format, ctx, iter)?;
                            env.stack.push(Variable::val(Val::Blob(bytes)));
                            return Ok(None);
                        }
                    }
                }
                return Err(Error::Custom("AgeBlobifyError".into()));
            },
            Self::PassphraseBlobify => {
                // Age.pass_blobify(passphrase: str, format: str = 'stof', context?: obj) -> blob
                if let Some(context_var) = env.stack.pop() {
                    if let Some(format_var) = env.stack.pop() {
                        if let Some(pass_var) = env.stack.pop() {
                            let mut format = "stof".to_string();
                            match format_var.read().deref() {
                                Val::Str(fmt) => {
                                    format = fmt.to_string();
                                },
                                Val::Void |
                                Val::Null => {},
                                _ => {
                                    return Err(Error::StdBlobify("format must be a string content type or format identifier and must be made available to the graph explicitely by each runtime".to_string()))
                                }
                            }

                            let mut ctx = None;
                            match context_var.read().deref() {
                                Val::Obj(nref) => {
                                    ctx = Some(nref.clone());
                                },
                                Val::Void |
                                Val::Null => {},
                                _ => {
                                    return Err(Error::StdBlobify("context must be an object".to_string()));
                                },
                            }

                            let recipient;
                            match pass_var.read().deref() {
                                Val::Str(pubkey) => {
                                    let passphrase = SecretString::from(pubkey.to_string());
                                    recipient = age::scrypt::Recipient::new(passphrase);
                                },
                                _ => {
                                    return Err(Error::Custom("age passphrase blobify empty recipient".into()));
                                }
                            }

                            let bytes = graph.age_encrypt_export(&format, ctx, std::iter::once(&recipient as _))?;
                            env.stack.push(Variable::val(Val::Blob(bytes)));
                            return Ok(None);
                        }
                    }
                }
                return Err(Error::Custom("AgePassphraseBlobifyError".into()));
            },
            Self::Generate => {
                // Age.generate(context: obj = self) -> Data<Age>
                let mut context = env.self_ptr();
                if let Some(context_var) = env.stack.pop() {
                    if let Some(ctx) = context_var.try_obj() {
                        context = ctx;
                    }
                }
                
                let identity = AgeIdentity { id: AgeKey::generate() };
                let name = SId::default();
                let id = name.clone();
                if let Some(dref) = graph.insert_stof_data(&context, name, Box::new(identity), Some(id)) {
                    env.stack.push(Variable::val(Val::Data(dref)));
                    return Ok(None);
                }
                return Err(Error::Custom("AgeGenerateError".into()));
            },
            Self::PubKey => {
                if let Some(age_identity_var) = env.stack.pop() {
                    if let Some(identity) = age_identity(graph, &age_identity_var)? {
                        env.stack.push(Variable::val(Val::Str(identity.public().into())));
                        return Ok(None);
                    }
                }
                return Err(Error::Custom("AgePubKeyError".into()));
            },
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_identities_load_either_kind() {
        // a Data<Age> is stored as its secret key: one saved before post-quantum keys (classic) loads as it was
        let classic: AgeIdentity = serde_json::from_str(r#"{"id":"AGE-SECRET-KEY-15ESMGSEHCU08LYXF5U5QRMHP00X5JE7JV9SJ3ESC87FQ3YJA44AQ8NGZTX"}"#).unwrap();
        assert!(matches!(classic.id, AgeKey::Classic(_)));
        assert_eq!(classic.id.public(), "age12rdu42c5usgecjjgw3rhccqec7l5v4238edj044nrqyr7s3c3v2qw8stcs");

        let made = AgeIdentity { id: AgeKey::generate() };
        let saved = serde_json::to_string(&made).unwrap();
        assert!(saved.contains("AGE-SECRET-KEY-PQ-1"));
        let loaded: AgeIdentity = serde_json::from_str(&saved).unwrap();
        assert!(matches!(loaded.id, AgeKey::Pq(_)));
        assert_eq!(loaded.id.public(), made.id.public());
        assert!(made.id.public().starts_with("age1pq1"));
    }
}
