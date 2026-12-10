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

use crate::runtime::Item;
use core::str;
use std::{ops::Deref, sync::Arc};

#[cfg(feature = "http")]
use web_time::Duration;
#[cfg(feature = "http")]
use std::str::FromStr;
#[cfg(feature = "http")]
use std::ops::DerefMut;
#[cfg(feature = "http")]
use bytes::Bytes;
#[cfg(feature = "http")]
use imbl::OrdMap;
#[cfg(feature = "http")]
use lazy_static::lazy_static;
#[cfg(feature = "http")]
use reqwest::{header::{HeaderMap, HeaderName, CONTENT_TYPE}, Method};
#[cfg(feature = "http")]
use rustc_hash::{FxHashMap, FxHashSet};
#[cfg(feature = "http")]
use crate::runtime::{wake, WakeRef, NumT};

use arcstr::{literal, ArcStr};
#[cfg(feature = "http")]
use imbl::vector;
use serde::{Deserialize, Serialize};
use crate::{model::{Graph, LibFunc, Param, Profile}, runtime::{Error, Num, Type, Units, Val, Variable, instruction::{Instruction, Instructions}, instructions::Base, proc::ProcEnv}};

#[cfg(all(feature = "http", feature = "tokio"))]
use reqwest::Client;

#[cfg(all(feature = "http", not(feature = "tokio")))]
use reqwest::blocking::Client;

#[cfg(feature = "tokio")]
use tokio::sync::Semaphore;


#[cfg(feature = "http")]
lazy_static! {
    // many APIs (Ex. GitHub) reject requests without a User-Agent; requests can still set their own
    static ref HTTP_CLIENT: Arc<Client> = Arc::new(client!(Client, false, false));
    /// For documents allowed any host but not the private network (the default with `allow_http()`): refuses
    /// private addresses after DNS and on every redirect.
    static ref HTTP_CLIENT_PUBLIC: Arc<Client> = Arc::new(client!(Client, true, false));
    /// For requests carrying a key (`Http::secret`): redirects only on the same host, so a key in a header (which
    /// reqwest only strips for Authorization and cookies) never follows a redirect to another host.
    static ref HTTP_CLIENT_KEYED: Arc<Client> = Arc::new(client!(Client, false, true));
    static ref HTTP_CLIENT_PUBLIC_KEYED: Arc<Client> = Arc::new(client!(Client, true, true));
}

#[cfg(feature = "http")]
/// The shared client for a request: public-only or not, keyed (same-host redirects) or not.
fn shared_client(public: bool, keyed: bool) -> &'static Client {
    match (public, keyed) {
        (false, false) => &HTTP_CLIENT,
        (true, false) => &HTTP_CLIENT_PUBLIC,
        (false, true) => &HTTP_CLIENT_KEYED,
        (true, true) => &HTTP_CLIENT_PUBLIC_KEYED,
    }
}

#[cfg(feature = "http")]
/// An HTTP client (async or blocking), public-only or not.
macro_rules! client {
    ($client:ty, $public:expr, $keyed:expr) => {{
        let mut builder = <$client>::builder().user_agent(USER_AGENT);
        if $public {
            builder = builder.dns_resolver(Arc::new(PublicDns));
        }
        if $public || $keyed {
            builder = builder.redirect(redirects($public, $keyed));
        }
        builder.build().unwrap_or_else(|_| <$client>::new())
    }};
}
#[cfg(feature = "http")]
use client;


#[cfg(feature = "http")]
/// Is this address on this machine, a private network, or link-local (where cloud metadata services live)?
/// Includes the IPv4 addresses written as IPv6 (`::ffff:10.0.0.1`).
pub fn private_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast()
                || a == 0                              // "this network"
                || (a == 100 && (64..128).contains(&b)) // shared address space (carrier-grade NAT)
                || (a == 192 && b == 0 && ip.octets()[2] == 0) // IETF protocol assignments
                || a >= 240                            // reserved
        },
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() { return private_ip(IpAddr::V4(v4)); }
            let first = ip.segments()[0];
            ip.is_loopback() || ip.is_unspecified()
                || (first & 0xfe00) == 0xfc00 // unique local
                || (first & 0xffc0) == 0xfe80 // link-local
        },
    }
}

#[cfg(feature = "http")]
/// Is this host name one that only means something on this machine or a private network?
/// (`localhost`, `*.localhost`, `*.local`, `*.internal` (incl. `metadata.google.internal`), and `metadata`)
pub fn private_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost" || host == "metadata"
        || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal")
        || host == "internal"
}

#[cfg(feature = "http")]
/// May a document that's allowed any host, but not the private network, send a request to this URL?
/// Checks the host as written (a name, or an IP address); `PublicDns` checks what a name resolves to.
pub fn public_url(url: &reqwest::Url) -> Result<(), String> {
    let Some(host) = url.host_str() else { return Err("the URL has no host".into()) };
    // URLs are parsed the WHATWG way: IPv4 in any form (Ex. 2130706433, 0x7f.1) is already a dotted address here
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<std::net::IpAddr>() {
        Ok(ip) if private_ip(ip) => Err(format!("{ip} is a private network address")),
        Ok(_) => Ok(()),
        Err(_) if private_name(host) => Err(format!("{host} is a private network name")),
        Err(_) => Ok(()),
    }
}

#[cfg(feature = "http")]
/// Resolves host names, keeping only public addresses (fails if there are none).
struct PublicDns;
#[cfg(feature = "http")]
impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            #[cfg(feature = "tokio")]
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            #[cfg(not(feature = "tokio"))]
            let addrs: Vec<std::net::SocketAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), 0))?.collect();

            let public: Vec<std::net::SocketAddr> = addrs.into_iter().filter(|addr| !private_ip(addr.ip())).collect();
            if public.is_empty() {
                return Err(format!("{host} resolves to a private network address, which this document may not reach (the host can allow it)").into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(feature = "http")]
/// Follow redirects (up to 10, like the default): never to a private network host when `public`, and only on the
/// request's own host when `keyed` (it carries a key from `Http::secret`).
fn redirects(public: bool, keyed: bool) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        if keyed {
            let first = attempt.previous().first().map(|url| (url.host_str().map(str::to_lowercase), url.port_or_known_default()));
            let next = (attempt.url().host_str().map(str::to_lowercase), attempt.url().port_or_known_default());
            if first.is_some_and(|first| first != next) {
                let message = format!("redirected to {}, another host, with a key from Http::secret (not followed)", attempt.url());
                return attempt.error(message);
            }
        }
        if public {
            if let Err(error) = public_url(attempt.url()) {
                let message = format!("redirected to {}: {error}, which this document may not reach", attempt.url());
                return attempt.error(message);
            }
        }
        attempt.follow()
    })
}


/// The start of a key's placeholder (`Http::secret`); the key's name and `}}` follow.
pub const SECRET_OPEN: &str = "{{stof.secret:";
/// The end of a key's placeholder.
pub const SECRET_CLOSE: &str = "}}";

/// Is this a name a key can have (letters, digits, `_`, `-`, `.`)?
pub fn secret_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// The placeholder for a key: what `Http::secret(name)` gives document code.
pub fn secret_placeholder(name: &str) -> String {
    format!("{SECRET_OPEN}{name}{SECRET_CLOSE}")
}

/// A document's own key (`Http::secret(name, key, hosts)`): kept unless the host gave a key with that name.
fn document_secret(graph: &mut Graph, name: &str, key: &str, hosts: Val) -> Result<(), Error> {
    if !graph.confined.is_empty() {
        return Err(Error::HttpArgs("a confined sealed part can't give keys".into()));
    }
    let mut listed = Vec::new();
    if let Val::List(items) = hosts {
        for item in *items {
            match &*item.read() {
                Val::Str(host) if !host.trim().is_empty() => listed.push(host.to_string()),
                _ => return Err(Error::HttpArgs("Http::secret's hosts must be host names (Ex. ['api.openai.com'])".into())),
            }
        }
    }
    if listed.is_empty() {
        return Err(Error::HttpArgs(format!("the key '{name}' needs the hosts it may go to (Ex. Http::secret('{name}', key, ['api.example.com']))")));
    }
    if graph.http_secrets.as_ref().and_then(|secrets| secrets.get(name)).is_some_and(|secret| !secret.document) {
        return Ok(()); // the host's key wins
    }
    graph.http_secret(name, key, listed);
    if let Some(secret) = graph.http_secrets.as_mut().and_then(|secrets| Arc::make_mut(secrets).get_mut(name)) {
        secret.document = true;
    }
    Ok(())
}

#[cfg(feature = "http")]
/// Put the host's keys in place of their placeholders in a header value (or bearer token) for a request to `url`.
/// Returns the value and whether it carries a key. A key that isn't there, or isn't for this URL's host, is an error.
fn fill_secrets(value: &str, url: &str, graph: &Graph) -> Result<(String, bool), Error> {
    if !value.contains(SECRET_OPEN) { return Ok((value.to_string(), false)); }
    let mut filled = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find(SECRET_OPEN) {
        filled.push_str(&rest[..start]);
        let after = &rest[start + SECRET_OPEN.len()..];
        let Some(end) = after.find(SECRET_CLOSE) else {
            filled.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = &after[..end];
        let secret = graph.http_secrets.as_ref().and_then(|secrets| secrets.get(name));
        let Some(secret) = secret else {
            return Err(Error::HttpSendError(format!("no key named '{name}' for Http::secret (the host gives keys with secret(..), or the document with Http::secret(name, key, hosts))")));
        };
        let allowed = reqwest::Url::parse(url).is_ok_and(|parsed| host_allowed(&parsed, &Some(Arc::new(secret.hosts.clone()))));
        if !allowed {
            return Err(Error::HttpSendError(format!("the key '{name}' may not go to {url} (the host gave it for other hosts)")));
        }
        filled.push_str(&secret.key);
        rest = &after[end + SECRET_CLOSE.len()..];
    }
    filled.push_str(rest);
    Ok((filled, true))
}


#[cfg(feature = "tokio")]
lazy_static! {
    static ref HTTP_BACKPRESSURE_SEMAPHORE: Arc<Semaphore> = Arc::new(Semaphore::new(100));
}


pub mod sse;
pub mod sign;
pub mod aws;
#[cfg(feature = "http")]
pub mod stream;
#[cfg(feature = "http")]
use stream::{HttpStream, Source, Waiter};

/// Http library name.
pub(self) const HTTP_LIB: ArcStr = literal!("Http");

#[cfg(feature = "http")]
/// Default User-Agent for Http.fetch requests.
const USER_AGENT: &str = concat!("stof/", env!("CARGO_PKG_VERSION"));


/// Insert the Http library into a graph.
pub fn insert_http_lib(graph: &mut Graph) {
    // Http.secret(name: str, key: str = null, hosts: list = null) -> str
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "secret".into(),
        is_async: false,
        docs: r#"# Http::secret(name: str, key: str = null, hosts: list = null) -> str
A placeholder for a key (Ex. an API key), to use in a request's headers or `bearer`. When the request is sent, the key goes in place of the placeholder, but only for the hosts it was given for: a request that carries it anywhere else fails, and it follows redirects only on the same host. Printing, storing, or sending the placeholder anywhere else gives the placeholder.

Hosts give keys with `secret(name, key, hosts)` (`StofDoc.secret`, `Doc.secret`, `Graph::http_secret`), and code never sees them. A document can give its own too, with `key` and `hosts` (Ex. from an environment variable when the CLI runs it): it has the key then, so this is for your own documents. A key the host gave with that name wins (the document's is ignored), so an app can always give its own. A confined sealed part can't give keys.
```rust
const resp = await Http::fetch('https://api.anthropic.com/v1/models', headers = { 'x-api-key': Http::secret('anthropic') });
Http::secret('openai', env('OPENAI_API_KEY'), ['api.openai.com']); // the document's own key
```"#.into(),
        params: crate::params![
            Param { name: "name".into(), param_type: Type::Str, default: None },
            Param { name: "key".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "hosts".into(), param_type: Type::List, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::Secret));
            Ok(instructions)
        })
    });

    #[cfg(feature = "http")]
    // Http.fetch(url: str, method: str, body: blob | str, headers: map, timeout: s, query: map, bearer: str) -> map;
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "fetch".into(),
        is_async: true,
        docs: r#"# async Http::fetch(url: str, method: str = "get", body: str | blob = null, headers: map = null, timeout: seconds = null, query: map = null, bearer: str = null, max: bytes = null, sign: map = null) -> Promise<map>
Make an HTTP request, using the thread pool in the background so that other Stof processes can continue running. `max` is the largest response body it reads (Ex. `10MB`); by default, the call's memory limit (the host's max memory, 256 MB unless it's changed). A larger response isn't read: the response map has an `error` instead (and no status).

`sign` signs the request as sent, with a key the document can't read: `{'aws': Http::secret('aws'), 'region': 'us-east-1', 'service': 'bedrock'}` signs it with AWS Signature Version 4, where the host's key is `access key id:secret access key` (and `:session token` for temporary credentials), given for the service's hosts (Ex. `doc.secret('aws', key, ['bedrock-runtime.us-east-1.amazonaws.com'])`).
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert(Http::text(resp).len() > 100); // response map: status, ok, headers, content_type, bytes
```"#.into(),
        params: crate::params![
            Param { name: "url".into(), param_type: Type::Str, default: None },
            Param { name: "method".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Str("get".into())))) },
            Param { name: "body".into(), param_type: Type::Union(vector![Type::Blob, Type::Str]), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "headers".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "timeout".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "query".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "bearer".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "max".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "sign".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let wake_ref = WakeRef::default();
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::SendRequest(wake_ref.clone(), false)));
            instructions.push(Arc::new(Base::CtrlSleepRef(wake_ref)));
            Ok(instructions)
        })
    });

    #[cfg(feature = "http")]
    // Http.stream(url, method, body, headers, timeout, query, bearer, max, idle) -> map
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "stream".into(),
        is_async: true,
        docs: r#"# async Http::stream(url: str, method: str = "get", body: str | blob = null, headers: map = null, timeout: seconds = null, query: map = null, bearer: str = null, max: bytes = null, idle: seconds = null, sign: map = null) -> Promise<map>
Make an HTTP request whose body is read as it arrives (Ex. a model's answer streamed as server-sent events). It returns once the response's status and headers are in: the same map as `Http::fetch` (`status`, `ok`, `headers`, `content_type`, or `error`), without `bytes`. Read the body with `Http::next`, and stop early with `Http::close`. `max` caps the whole body (by default the call's memory limit), `idle` caps the time between chunks, and `timeout` the whole request. `sign` signs it, as for `Http::fetch`. Any call can read it: it stays open until it's read to its end, closed, or the document goes away, or until the call that opened it fails or is stopped (a call that returns leaves it open for later calls, Ex. `ai.forward`, then `ai.forward_next`).
```rust
const resp = await Http::stream('https://api.example.com/events', 'post', body, headers, idle = 30s);
if (!resp['ok']) throw(resp['status']);
loop {
    const ev = await Http::next(resp, 'sse');
    if (ev == null) break;
    pln(ev['event'], ': ', ev['data']);
}
```"#.into(),
        params: crate::params![
            Param { name: "url".into(), param_type: Type::Str, default: None },
            Param { name: "method".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Str("get".into())))) },
            Param { name: "body".into(), param_type: Type::Union(vector![Type::Blob, Type::Str]), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "headers".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "timeout".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "query".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "bearer".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "max".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "idle".into(), param_type: Type::Num(NumT::Float), default: Some(Arc::new(Base::Literal(Val::Null))) },
            Param { name: "sign".into(), param_type: Type::Map, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let wake_ref = WakeRef::default();
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::SendRequest(wake_ref.clone(), true)));
            instructions.push(Arc::new(Base::CtrlSleepRef(wake_ref)));
            Ok(instructions)
        })
    });

    #[cfg(feature = "http")]
    // Http.next(response: map, mode: str = null) -> blob | map | null
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "next".into(),
        is_async: true,
        docs: r#"# async Http::next(response: map, mode: str = null) -> Promise<blob | map | null>
The next part of a streamed body (`Http::stream`), once it arrives (other processes run meanwhile): a blob of the bytes that came in, or with `mode` 'sse', the next server-sent event as a map (`event`, 'message' when the server named none; `data`, its data lines joined; `id`, the last event ID or null), or with `mode` 'aws', the next AWS event stream message (Ex. Bedrock's) as a map (`event`, its event or exception type; `type`, 'event', 'exception', or 'error'; `data`, its payload as text). Null once the body has ended (or the stream was closed). An error the download hit (too large, `idle` passed, the connection dropped) is thrown, once.
```rust
const resp = await Http::stream(url);
let body = '';
loop {
    const chunk = await Http::next(resp);
    if (chunk == null) break;
    body += chunk as str;
}
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
            Param { name: "mode".into(), param_type: Type::Str, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::NextChunk));
            Ok(instructions)
        })
    });

    #[cfg(feature = "http")]
    // Http.close(response: map) -> bool
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "close".into(),
        is_async: false,
        docs: r#"# Http::close(response: map) -> bool
Stop reading a streamed body (`Http::stream`): the download stops and the connection closes. Returns whether it was still open. A stream also closes once it ends, and with a call that opened it and failed or was stopped.
```rust
const resp = await Http::stream(url);
const first = await Http::next(resp);
Http::close(resp);
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::CloseStream));
            Ok(instructions)
        })
    });

    // Http.parse(response: map, context: obj = self) -> obj
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "parse".into(),
        is_async: false,
        docs: r#"# Http::parse(response: map, context: obj = self) -> obj
Parse an HTTP response into the context object (also the return value), using the response "Content-Type" header as a Stof format (binary import). Default content type if not found in response headers is "stof". Will throw an error if the format isn't accepted by this graph, or if the body doesn't exist.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = new {};
try Http::parse(resp, body);
catch { /* didn't work out.. */ }
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
            Param { name: "context".into(), param_type: Type::Void, default: Some(Arc::new(Base::Literal(Val::Null))) },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::ParseResponse));
            Ok(instructions)
        })
    });

    // Http.text(response: map) -> str
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "text".into(),
        is_async: false,
        docs: r#"# Http::text(response: map) -> str
Extract a UTF-8 text body from this response map (Equivalent to Http::blob(response) as str).
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = Http::text(resp);
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::TextBody));
            Ok(instructions)
        })
    });

    // Http.size(response: map) -> bytes
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "size".into(),
        is_async: false,
        docs: r#"# Http::size(response: map) -> bytes
Extract the response body size in bytes.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const mib_body_size = Http::size(resp) as MiB;
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::BodySize));
            Ok(instructions)
        })
    });

    // Http.blob(response: map) -> blob
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "blob".into(),
        is_async: false,
        docs: r#"# Http::blob(response: map) -> blob
Extract the body of this response as bytes.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = Http::blob(resp);
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::BlobBody));
            Ok(instructions)
        })
    });

    // Http.success(response: map) -> bool
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "success".into(),
        is_async: false,
        docs: r#"# Http::success(response: map) -> bool
Was the request successful? Meaning, is the response 'status' between [200, 299]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert(Http::success(resp));
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::ResponseSuccess));
            Ok(instructions)
        })
    });

    // Http.client_error(response: map) -> bool
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "client_error".into(),
        is_async: false,
        docs: r#"# Http::client_error(response: map) -> bool
Was the request a client error? Meaning, is the response 'status' between [400, 499]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert_not(Http::client_error(resp));
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::ClientError));
            Ok(instructions)
        })
    });

    // Http.server_error(response: map) -> bool
    graph.insert_libfunc(LibFunc {
        library: HTTP_LIB.clone(),
        name: "server_error".into(),
        is_async: false,
        docs: r#"# Http::server_error(response: map) -> bool
Was the request a server error? Meaning, is the response 'status' between [500, 599]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert_not(Http::server_error(resp));
```"#.into(),
        params: crate::params![
            Param { name: "response".into(), param_type: Type::Map, default: None },
        ],
        return_type: None,
        unbounded_args: false,
        args_to_symbol_table: false,
        func: Arc::new(move |_as_ref, _arg_count, _env, _graph| {
            let mut instructions = Instructions::default();
            instructions.push(Arc::new(HttpIns::ServerError));
            Ok(instructions)
        })
    });
}

#[cfg(feature = "http")]
pub(self) struct HTTPRequest {
    pub url: String,
    pub method: Method,
    pub headers: HeaderMap,
    pub bearer: Option<String>,
    pub body: Option<Bytes>,
    pub timeout: Option<Duration>,
    pub query: Option<FxHashMap<String, String>>,

    /// The largest response body it reads (bytes), if any.
    pub max: Option<usize>,

    /// Put results from the request into this value.
    pub results: crate::runtime::ValRef<Val>,

    /// Call wake at the end so that the process resumes with the results.
    pub waker: WakeRef,

    /// Hosts this request may reach (None for any), checked again after redirects.
    pub hosts: Option<Arc<FxHashSet<String>>>,

    /// Any host but the private network (no host list, and the host didn't allow the private network).
    pub public_only: bool,

    /// The host lists of the confined sealed parts that made this request (each must allow it, after redirects too).
    pub scopes: Vec<Arc<FxHashSet<String>>>,

    /// Does it carry a key from `Http::secret`? Then it follows redirects only on the same host.
    pub keyed: bool,
}
#[cfg(feature = "http")]
impl HTTPRequest {
    #[allow(unused)]
    /// Send this http request with the given process env (potentially blocking).
    /// Put results into the results map.
    pub fn send(self, env: &mut ProcEnv) {
        #[cfg(feature = "tokio")]
        {
            if let Some(handle) = &env.tokio_runtime {
                handle.spawn(async move {
                    let _permit = HTTP_BACKPRESSURE_SEMAPHORE.acquire().await;
                    let client: &Client = shared_client(self.public_only, self.keyed);
                    let mut builder = client.request(self.method, self.url);
                    builder = builder.headers(self.headers);
                    
                    if let Some(bearer) = self.bearer {
                        builder = builder.bearer_auth(bearer);
                    }
                    if let Some(body) = self.body {
                        builder = builder.body(body);
                    }
                    if let Some(timeout) = self.timeout {
                        builder = builder.timeout(timeout);
                    }
                    if let Some(query) = self.query {
                        builder = builder.query(&query);
                    }

                    if let Ok(request) = builder.build() {
                        match client.execute(request).await {
                            Ok(response) if !host_allowed(response.url(), &self.hosts) || !scopes_allow(&self.scopes, response.url()) => {
                                // redirected away from the allowed hosts: the response isn't returned
                                error_result(&self.results, format!("redirected to {}, which is not an allowed host", response.url()));
                            },
                            Ok(response) => {
                                let status = response.status();
                                let headers = response.headers().clone();
                                let response_body = read_body_async(response, self.max).await;

                                let mut results = self.results.write();
                                match results.deref_mut() {
                                    Val::Map(results) => {
                                        results.insert(Item::new(Val::Str("status".into())), Item::new(Val::Num(Num::Int(status.as_u16() as i64))));
                                        results.insert(Item::new(Val::Str("ok".into())), Item::new(Val::Bool(status.is_success())));

                                        let mut result_headers = OrdMap::default();
                                        for (k, v) in &headers {
                                            if let Ok(val) = v.to_str() {
                                                result_headers.insert(Item::new(Val::Str(k.as_str().into())), Item::new(Val::Str(val.into())));
                                            }
                                        }
                                        results.insert(Item::new(Val::Str("headers".into())), Item::new(Val::Map(result_headers)));
                                    
                                        if let Some(ctype) = headers.get(CONTENT_TYPE) {
                                            if let Ok(val) = ctype.to_str() {
                                                results.insert(Item::new(Val::Str("content_type".into())), Item::new(Val::Str(val.into())));
                                            }
                                        }

                                        match response_body {
                                            Ok(bytes) => { results.insert(Item::new(Val::Str("bytes".into())), Item::new(Val::Blob(bytes))); },
                                            // too large (or cut off): the response is an error, without its status
                                            Err(error) => { results.clear(); results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(error.into()))); },
                                        }
                                    },
                                    _ => {},
                                }
                            },
                            Err(error) => {
                                let mut results = self.results.write();
                                match results.deref_mut() {
                                    Val::Map(results) => {
                                        results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(describe(&error).into())));
                                    },
                                    _ => {},
                                }
                            }
                        }
                    }
                    wake(&self.waker); // wake the process that is waiting
                });
            } else {
                // no runtime to work with, so fall back on a blocking client... boo
                let client = client!(reqwest::blocking::Client, self.public_only, self.keyed);
                let mut builder = client.request(self.method, self.url);
                builder = builder.headers(self.headers);
                
                if let Some(bearer) = self.bearer {
                    builder = builder.bearer_auth(bearer);
                }
                if let Some(body) = self.body {
                    builder = builder.body(body);
                }
                if let Some(timeout) = self.timeout {
                    builder = builder.timeout(timeout);
                }
                if let Some(query) = self.query {
                    builder = builder.query(&query);
                }

                if let Ok(request) = builder.build() {
                    match client.execute(request) {
                        Ok(response) if !host_allowed(response.url(), &self.hosts) || !scopes_allow(&self.scopes, response.url()) => {
                            // redirected away from the allowed hosts: the response isn't returned
                            error_result(&self.results, format!("redirected to {}, which is not an allowed host", response.url()));
                        },
                        Ok(response) => {
                            let status = response.status();
                            let headers = response.headers().clone();
                            let response_body = read_body(response, self.max);

                            let mut results = self.results.write();
                            match results.deref_mut() {
                                Val::Map(results) => {
                                    results.insert(Item::new(Val::Str("status".into())), Item::new(Val::Num(Num::Int(status.as_u16() as i64))));
                                    results.insert(Item::new(Val::Str("ok".into())), Item::new(Val::Bool(status.is_success())));

                                    let mut result_headers = OrdMap::default();
                                    for (k, v) in &headers {
                                        if let Ok(val) = v.to_str() {
                                            result_headers.insert(Item::new(Val::Str(k.as_str().into())), Item::new(Val::Str(val.into())));
                                        }
                                    }
                                    results.insert(Item::new(Val::Str("headers".into())), Item::new(Val::Map(result_headers)));
                                
                                    if let Some(ctype) = headers.get(CONTENT_TYPE) {
                                        if let Ok(val) = ctype.to_str() {
                                            results.insert(Item::new(Val::Str("content_type".into())), Item::new(Val::Str(val.into())));
                                        }
                                    }

                                    match response_body {
                                        Ok(bytes) => { results.insert(Item::new(Val::Str("bytes".into())), Item::new(Val::Blob(bytes))); },
                                        // too large (or cut off): the response is an error, without its status
                                        Err(error) => { results.clear(); results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(error.into()))); },
                                    }
                                },
                                _ => {},
                            }
                        },
                        Err(error) => {
                            let mut results = self.results.write();
                            match results.deref_mut() {
                                Val::Map(results) => {
                                    results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(describe(&error).into())));
                                },
                                _ => {},
                            }
                        }
                    }
                }
                wake(&self.waker); // wake the process that is waiting
            }
        }

        #[cfg(not(feature = "tokio"))]
        {
            let client: &Client = shared_client(self.public_only, self.keyed);
            let mut builder = client.request(self.method, self.url);
            builder = builder.headers(self.headers);
            
            if let Some(bearer) = self.bearer {
                builder = builder.bearer_auth(bearer);
            }
            if let Some(body) = self.body {
                builder = builder.body(body);
            }
            if let Some(timeout) = self.timeout {
                builder = builder.timeout(timeout);
            }
            if let Some(query) = self.query {
                builder = builder.query(&query);
            }

            if let Ok(request) = builder.build() {
                match client.execute(request) {
                    Ok(response) if !host_allowed(response.url(), &self.hosts) || !scopes_allow(&self.scopes, response.url()) => {
                        // redirected away from the allowed hosts: the response isn't returned
                        error_result(&self.results, format!("redirected to {}, which is not an allowed host", response.url()));
                    },
                    Ok(response) => {
                        let status = response.status();
                        let headers = response.headers().clone();
                        let response_body = read_body(response, self.max);

                        let mut results = self.results.write();
                        match results.deref_mut() {
                            Val::Map(results) => {
                                results.insert(Item::new(Val::Str("status".into())), Item::new(Val::Num(Num::Int(status.as_u16() as i64))));
                                results.insert(Item::new(Val::Str("ok".into())), Item::new(Val::Bool(status.is_success())));

                                let mut result_headers = OrdMap::default();
                                for (k, v) in &headers {
                                    if let Ok(val) = v.to_str() {
                                        result_headers.insert(Item::new(Val::Str(k.as_str().into())), Item::new(Val::Str(val.into())));
                                    }
                                }
                                results.insert(Item::new(Val::Str("headers".into())), Item::new(Val::Map(result_headers)));
                            
                                if let Some(ctype) = headers.get(CONTENT_TYPE) {
                                    if let Ok(val) = ctype.to_str() {
                                        results.insert(Item::new(Val::Str("content_type".into())), Item::new(Val::Str(val.into())));
                                    }
                                }

                                match response_body {
                                    Ok(bytes) => { results.insert(Item::new(Val::Str("bytes".into())), Item::new(Val::Blob(bytes))); },
                                    // too large (or cut off): the response is an error, without its status
                                    Err(error) => { results.clear(); results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(error.into()))); },
                                }
                            },
                            _ => {},
                        }
                    },
                    Err(error) => {
                        let mut results = self.results.write();
                        match results.deref_mut() {
                            Val::Map(results) => {
                                results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(describe(&error).into())));
                            },
                            _ => {},
                        }
                    }
                }
            }
            wake(&self.waker); // wake the process that is waiting
        }
    }
}


#[cfg(feature = "http")]
impl HTTPRequest {
    /// Send this request with a streamed body: its results map gets the status and headers (or an error), plus the
    /// id of the stream `Http::next` reads, registered in the graph for the host call making it.
    pub fn open_stream(self, env: &mut ProcEnv, graph: &mut Graph, idle: Option<Duration>) {
        let alive = Arc::downgrade(&env.alive);

        #[cfg(feature = "tokio")]
        if let Some(handle) = &env.tokio_runtime {
            let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, String>>(stream::STREAM_BUFFER);
            let waiter = Waiter::default();
            let id = graph.http_streams.insert(HttpStream::new(alive, Source::Channel { rx, waiter: waiter.clone(), task: None }));
            self.set_stream_id(id);

            let task = handle.spawn(async move {
                let permit = HTTP_BACKPRESSURE_SEMAPHORE.acquire().await;
                let client: &Client = shared_client(self.public_only, self.keyed);
                let mut builder = client.request(self.method, self.url).headers(self.headers);
                if let Some(bearer) = self.bearer { builder = builder.bearer_auth(bearer); }
                if let Some(body) = self.body { builder = builder.body(body); }
                if let Some(timeout) = self.timeout { builder = builder.timeout(timeout); }
                if let Some(query) = self.query { builder = builder.query(&query); }
                let request = match builder.build() {
                    Ok(request) => request,
                    Err(error) => { error_result(&self.results, describe(&error)); wake(&self.waker); return; },
                };
                let mut response = match client.execute(request).await {
                    Ok(response) if !host_allowed(response.url(), &self.hosts) || !scopes_allow(&self.scopes, response.url()) => {
                        error_result(&self.results, format!("redirected to {}, which is not an allowed host", response.url()));
                        wake(&self.waker);
                        return;
                    },
                    Ok(response) => response,
                    Err(error) => { error_result(&self.results, describe(&error)); wake(&self.waker); return; },
                };
                drop(permit); // the request is made: a long stream doesn't hold back other requests
                head_into(&self.results, response.status(), response.headers());
                wake(&self.waker); // Http::stream returns with the head

                let mut read = 0usize;
                loop {
                    let next = match idle {
                        Some(idle) => match tokio::time::timeout(idle, response.chunk()).await {
                            Ok(next) => next,
                            Err(_) => {
                                let _ = tx.send(Err(format!("nothing arrived for {}s (Http.stream's idle)", idle.as_secs_f64()))).await;
                                break;
                            },
                        },
                        None => response.chunk().await,
                    };
                    match next {
                        Ok(Some(chunk)) => {
                            read += chunk.len();
                            if self.max.is_some_and(|max| read > max) {
                                let _ = tx.send(Err(too_large_stream(self.max.unwrap_or_default()))).await;
                                break;
                            }
                            if tx.send(Ok(chunk)).await.is_err() { break; } // closed: stop reading
                            waiter.notify();
                        },
                        Ok(None) => break,
                        Err(error) => {
                            let _ = tx.send(Err(describe(&error))).await;
                            break;
                        },
                    }
                }
                drop(tx);
                waiter.notify();
            });
            if let Some(stream) = graph.http_streams.get_mut(id) {
                if let Source::Channel { task: slot, .. } = &mut stream.source { *slot = Some(task.abort_handle()); }
            }
            return;
        }

        // no runtime to work with: read the body from the connection as Http::next asks for it
        let _ = idle; // the client's timeout is the only limit here
        let client = client!(reqwest::blocking::Client, self.public_only, self.keyed);
        let mut builder = client.request(self.method.clone(), self.url.clone()).headers(self.headers.clone());
        if let Some(bearer) = &self.bearer { builder = builder.bearer_auth(bearer); }
        if let Some(body) = &self.body { builder = builder.body(body.clone()); }
        if let Some(timeout) = self.timeout { builder = builder.timeout(timeout); }
        if let Some(query) = &self.query { builder = builder.query(query); }
        let source = match builder.build().map(|request| client.execute(request)) {
            Ok(Ok(response)) if !host_allowed(response.url(), &self.hosts) || !scopes_allow(&self.scopes, response.url()) => {
                error_result(&self.results, format!("redirected to {}, which is not an allowed host", response.url()));
                Source::Failed
            },
            Ok(Ok(response)) => {
                head_into(&self.results, response.status(), response.headers());
                Source::Blocking { response: Some(response), read: 0, max: self.max }
            },
            Ok(Err(error)) | Err(error) => {
                error_result(&self.results, describe(&error));
                Source::Failed
            },
        };
        let id = graph.http_streams.insert(HttpStream::new(alive, source));
        self.set_stream_id(id);
        wake(&self.waker);
    }

    /// Put the stream's id in the results map.
    fn set_stream_id(&self, id: u64) {
        if let Val::Map(results) = self.results.write().deref_mut() {
            results.insert(Item::new(Val::Str("stream".into())), Item::new(Val::Num(Num::Int(id as i64))));
        }
    }
}


#[cfg(feature = "http")]
/// Is this URL's host allowed (any host when there's no list)?
/// An entry is a host name (any port) or a host and port (Ex. "localhost:8080").
fn host_allowed(url: &reqwest::Url, hosts: &Option<Arc<FxHashSet<String>>>) -> bool {
    let Some(hosts) = hosts else { return true };
    let Some(host) = url.host_str() else { return false };
    let host = host.to_lowercase();
    if hosts.contains(&host) { return true; }
    match url.port_or_known_default() {
        Some(port) => hosts.contains(&format!("{host}:{port}")),
        None => false,
    }
}

#[cfg(feature = "http")]
/// Do the confined sealed parts that made a request allow this URL's host (each of their lists)?
fn scopes_allow(scopes: &[Arc<FxHashSet<String>>], url: &reqwest::Url) -> bool {
    scopes.iter().all(|hosts| host_allowed(url, &Some(hosts.clone())))
}

#[cfg(all(feature = "http", feature = "tokio"))]
/// A response's body, up to `max` bytes (a larger one is an error, and isn't read past the limit).
async fn read_body_async(mut response: reqwest::Response, max: Option<usize>) -> Result<Bytes, String> {
    if let (Some(max), Some(length)) = (max, response.content_length()) {
        if length as usize > max { return Err(too_large(max)); }
    }
    let mut body = bytes::BytesMut::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if max.is_some_and(|max| body.len() + chunk.len() > max) { return Err(too_large(max.unwrap_or_default())); }
                body.extend_from_slice(&chunk);
            },
            Ok(None) => return Ok(body.freeze()),
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[cfg(feature = "http")]
/// A response's body (blocking client), up to `max` bytes (a larger one is an error, and isn't read past the limit).
fn read_body(response: reqwest::blocking::Response, max: Option<usize>) -> Result<Bytes, String> {
    use std::io::Read;
    if let (Some(max), Some(length)) = (max, response.content_length()) {
        if length as usize > max { return Err(too_large(max)); }
    }
    let mut body = Vec::new();
    let read = match max {
        Some(max) => response.take(max as u64 + 1).read_to_end(&mut body),
        None => { let mut response = response; response.read_to_end(&mut body) },
    };
    if let Err(error) = read { return Err(error.to_string()); }
    if max.is_some_and(|max| body.len() > max) { return Err(too_large(max.unwrap_or_default())); }
    Ok(Bytes::from(body))
}

#[cfg(feature = "http")]
/// A request error with its causes (reqwest's own message is often only the outer one, Ex. "error following
/// redirect", while the reason is in its source).
fn describe(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) { text.push_str(": "); text.push_str(&cause_text); }
        source = cause.source();
    }
    text
}

#[cfg(feature = "http")]
fn too_large(max: usize) -> String {
    format!("the response is larger than {max} bytes (Http.fetch's max, by default the call's memory limit)")
}

/// The error for reading the body of a response that has none: the request's own error when it failed (Ex. the
/// connection was refused), so the reason isn't lost.
fn no_body(response: &imbl::OrdMap<Item, Item>, reader: &str) -> Error {
    match response.get(&Item::new(Val::Str("error".into()))) {
        Some(error) => Error::HttpSendError(format!("{reader}: the request failed, so there's no body: {}", error.read().to_string())),
        None => Error::HttpSendError(format!("{reader}: the response has no body ('bytes'): Ex. a streamed response, read with Http::next")),
    }
}

#[cfg(feature = "http")]
/// Put an error into a request's results map.
fn error_result(results: &crate::runtime::ValRef<Val>, error: String) {
    if let Val::Map(results) = results.write().deref_mut() {
        results.insert(Item::new(Val::Str("error".into())), Item::new(Val::Str(error.into())));
    }
}


#[cfg(feature = "http")]
/// Put a response's status and headers into its results map.
fn head_into(results: &crate::runtime::ValRef<Val>, status: reqwest::StatusCode, headers: &HeaderMap) {
    if let Val::Map(results) = results.write().deref_mut() {
        results.insert(Item::new(Val::Str("status".into())), Item::new(Val::Num(Num::Int(status.as_u16() as i64))));
        results.insert(Item::new(Val::Str("ok".into())), Item::new(Val::Bool(status.is_success())));
        let mut result_headers = OrdMap::default();
        for (k, v) in headers {
            if let Ok(val) = v.to_str() {
                result_headers.insert(Item::new(Val::Str(k.as_str().into())), Item::new(Val::Str(val.into())));
            }
        }
        results.insert(Item::new(Val::Str("headers".into())), Item::new(Val::Map(result_headers)));
        if let Some(ctype) = headers.get(CONTENT_TYPE) {
            if let Ok(val) = ctype.to_str() {
                results.insert(Item::new(Val::Str("content_type".into())), Item::new(Val::Str(val.into())));
            }
        }
    }
}

#[cfg(feature = "http")]
/// What `Http::next` gives: a value now, or wait for this waker and read again.
enum Next {
    Value(Val),
    Wait(WakeRef),
}

#[cfg(feature = "http")]
#[derive(Clone, Copy, PartialEq)]
/// How Http::next reads a stream: its bytes, server-sent events, or AWS event stream messages.
enum ReadMode {
    Bytes,
    Sse,
    Aws,
}

#[cfg(feature = "http")]
/// Read the next chunk (or server-sent event) of a stream. Null once it has ended (or was closed); an error the
/// download hit (Ex. too large, idle too long, the connection dropped) is thrown once, and the stream closes.
fn next_chunk(graph: &mut Graph, id: u64, mode: ReadMode) -> Result<Next, Error> {
    graph.http_streams.prune();
    let Some(stream) = graph.http_streams.get_mut(id) else { return Ok(Next::Value(Val::Null)) };
    loop {
        // what's already read first
        if mode == ReadMode::Aws {
            if let Some(event) = aws::next_aws_event(&mut stream.buffer) {
                let event = match event {
                    Ok(event) => event,
                    Err(error) => {
                        graph.http_streams.remove(id);
                        return Err(Error::HttpSendError(error));
                    },
                };
                let mut map = OrdMap::default();
                map.insert(Item::new(Val::Str("event".into())), Item::new(Val::Str(event.event.into())));
                map.insert(Item::new(Val::Str("type".into())), Item::new(Val::Str(event.kind.into())));
                map.insert(Item::new(Val::Str("data".into())), Item::new(Val::Str(event.data.into())));
                return Ok(Next::Value(Val::Map(map)));
            }
        } else if mode == ReadMode::Sse {
            if let Some(event) = stream.sse.next_event(&mut stream.buffer, stream.ended) {
                let mut map = OrdMap::default();
                map.insert(Item::new(Val::Str("event".into())), Item::new(Val::Str(event.event.into())));
                map.insert(Item::new(Val::Str("data".into())), Item::new(Val::Str(event.data.into())));
                map.insert(Item::new(Val::Str("id".into())), Item::new(match event.id { Some(id) => Val::Str(id.into()), None => Val::Null }));
                return Ok(Next::Value(Val::Map(map)));
            }
        } else if !stream.buffer.is_empty() {
            let bytes = stream.buffer.split().freeze();
            return Ok(Next::Value(Val::Blob(bytes.to_vec().into())));
        }
        if stream.ended {
            graph.http_streams.remove(id);
            return Ok(Next::Value(Val::Null));
        }

        // then more from the download
        let more: Result<Option<Bytes>, Option<WakeRef>> = match &mut stream.source {
            #[cfg(feature = "tokio")]
            Source::Channel { rx, waiter, .. } => {
                use tokio::sync::mpsc::error::TryRecvError;
                match rx.try_recv() {
                    Ok(Ok(bytes)) => Ok(Some(bytes)),
                    Ok(Err(error)) => {
                        graph.http_streams.remove(id);
                        return Err(Error::HttpSendError(error));
                    },
                    Err(TryRecvError::Disconnected) => Ok(None),
                    Err(TryRecvError::Empty) => {
                        // leave a waker, then look once more: the task sends before it wakes, so either this sees
                        // what it sent, or its wake sees this waker
                        let waker = WakeRef::default();
                        waiter.set(waker.clone());
                        match rx.try_recv() {
                            Ok(Ok(bytes)) => { waiter.clear(); Ok(Some(bytes)) },
                            Ok(Err(error)) => {
                                graph.http_streams.remove(id);
                                return Err(Error::HttpSendError(error));
                            },
                            Err(TryRecvError::Disconnected) => { waiter.clear(); Ok(None) },
                            Err(TryRecvError::Empty) => Err(Some(waker)),
                        }
                    },
                }
            },
            Source::Blocking { response, read, max } => {
                use std::io::Read;
                match response {
                    None => Ok(None),
                    Some(body) => {
                        let mut buf = vec![0u8; 16 * 1024];
                        match body.read(&mut buf) {
                            Ok(0) => Ok(None),
                            Ok(n) => {
                                *read += n;
                                if max.is_some_and(|max| *read > max) {
                                    let max = max.unwrap_or_default();
                                    graph.http_streams.remove(id);
                                    return Err(Error::HttpSendError(too_large_stream(max)));
                                }
                                buf.truncate(n);
                                Ok(Some(Bytes::from(buf)))
                            },
                            Err(error) => {
                                graph.http_streams.remove(id);
                                return Err(Error::HttpSendError(error.to_string()));
                            },
                        }
                    },
                }
            },
            Source::Failed => Ok(None),
        };
        match more {
            Ok(Some(bytes)) => stream.buffer.extend_from_slice(&bytes),
            Ok(None) => stream.ended = true,
            Err(Some(waker)) => return Ok(Next::Wait(waker)),
            Err(None) => return Ok(Next::Value(Val::Null)),
        }
    }
}

#[cfg(feature = "http")]
fn too_large_stream(max: usize) -> String {
    format!("the streamed response is larger than {max} bytes (Http.stream's max, by default the call's memory limit)")
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// HTTP instructions.
pub(self) enum HttpIns {
    /// The placeholder for a host's key (Http.secret).
    Secret,
    #[cfg(feature = "http")]
    /// Send an HTTP request, creating a map on the stack with results (with a streamed body when true).
    SendRequest(WakeRef, bool),
    #[cfg(feature = "http")]
    /// The next chunk of a streamed body, or server-sent event: Http.next.
    NextChunk,
    #[cfg(feature = "http")]
    /// Close a streamed body: Http.close.
    CloseStream,
    /// Parse an HTTP response map into an object context, using the recieved content_type (or STOF/JSON by default..)
    ParseResponse,
    /// Extract a text response body.
    TextBody,
    /// Extract the size of the blob response body in bytes.
    BodySize,
    /// Extract a blob response body.
    BlobBody,
    /// Was the response successful (200 <= status <= 299)?
    ResponseSuccess,
    /// Client error response (400 <= status <= 499)?
    ClientError,
    /// Server error response (500 <= status <= 599)?
    ServerError,
}
#[typetag::serde(name = "HttpIns")]
impl Instruction for HttpIns {
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            Self::Secret => {
                let hosts = env.stack.pop().map(|var| var.get()).unwrap_or(Val::Null);
                let key = env.stack.pop().map(|var| var.get()).unwrap_or(Val::Null);
                let name = match env.stack.pop().map(|var| var.get()) {
                    Some(Val::Str(name)) => name,
                    _ => return Err(Error::HttpArgs("Http::secret needs the key's name (a string)".into())),
                };
                if !secret_name(&name) {
                    return Err(Error::HttpArgs(format!("'{name}' isn't a key name (letters, digits, '_', '-', and '.')")));
                }
                match key {
                    Val::Null | Val::Void => {},
                    Val::Str(key) => document_secret(graph, &name, &key, hosts)?,
                    _ => return Err(Error::HttpArgs("Http::secret's key must be a string".into())),
                }
                env.stack.push(Variable::val(Val::Str(secret_placeholder(&name).into())));
            },
            #[cfg(feature = "http")]
            // Http.fetch(..) -> map
            Self::SendRequest(waker, streamed) => {
                // create the HTTPRequest and use the sender to send it off to be executed in the background
                // Http.send(url: str, method: str, body: blob | str, headers: map, timeout: ms, query: map, bearer: str) -> map;
                // Http.stream(.., idle: s) -> map, the same with a streamed body
                let sign = match env.stack.pop().map(|var| var.get()) {
                    None | Some(Val::Void) | Some(Val::Null) => None,
                    Some(Val::Map(sign)) => Some(sign),
                    Some(_) => return Err(Error::HttpArgs(format!("sign must be a map (Ex. {{'aws': Http::secret('aws'), 'region': 'us-east-1', 'service': 'bedrock'}})"))),
                };
                let mut idle = None;
                if *streamed {
                    match env.stack.pop().map(|var| var.get()) {
                        None | Some(Val::Void) | Some(Val::Null) => {},
                        Some(Val::Num(num)) => {
                            let seconds = num.float(Some(Units::Seconds));
                            if !(seconds > 0.) || !seconds.is_finite() { return Err(Error::HttpArgs(format!("idle must be more than 0"))); }
                            idle = Some(Duration::from_secs_f64(seconds));
                        },
                        Some(_) => return Err(Error::HttpArgs(format!("idle must be a time (Ex. 30s)"))),
                    }
                }
                let mut url = String::default();
                let mut method = Method::GET;
                let mut headers = HeaderMap::default();
                let mut raw_headers: Vec<(HeaderName, String)> = Vec::new();
                let mut bearer: Option<String> = None;
                let mut body = None;
                let mut timeout = None;
                let mut query = None;
                let mut max = env.max_memory; // by default, the call's memory limit
                if let Some(max_var) = env.stack.pop() {
                    match max_var.read().deref() {
                        Val::Void |
                        Val::Null => {},
                        Val::Num(num) => {
                            let bytes = num.float(Some(Units::Bytes));
                            if !(bytes >= 0.) || !bytes.is_finite() { return Err(Error::HttpArgs(format!("max must be a size (Ex. 10MB)"))); }
                            max = Some(bytes as usize);
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("max must be a size (Ex. 10MB)")));
                        }
                    }
                }
                if let Some(bearer_var) = env.stack.pop() {
                    match bearer_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave empty
                        },
                        Val::Str(token) => {
                            bearer = Some(token.to_string());
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("bearer argument must be a string")));
                        }
                    }
                }
                if let Some(query_var) = env.stack.pop() {
                    match query_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave empty
                        },
                        Val::Map(query_map) => {
                            let mut qu = FxHashMap::default();
                            for (k, v) in query_map {
                                let key = k.read().print(&graph);
                                let value = v.read().print(&graph);
                                qu.insert(key, value);
                            }
                            query = Some(qu);
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("query argument must be a map")));
                        }
                    }
                }
                if let Some(timeout_var) = env.stack.pop() {
                    match timeout_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave empty
                        },
                        Val::Num(num) => {
                            let seconds = num.float(Some(Units::Seconds));
                            if !(seconds > 0.) || !seconds.is_finite() { return Err(Error::HttpArgs(format!("timeout must be more than 0"))); }
                            timeout = Some(Duration::from_secs_f64(seconds)); // fractions too (Ex. 500ms)
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("timeout must be a number")));
                        }
                    }
                }
                if let Some(headers_var) = env.stack.pop() {
                    match headers_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave empty
                        },
                        Val::Map(header_map) => {
                            for (k, v) in header_map {
                                let key = k.read().print(&graph);
                                if let Ok(name) = HeaderName::from_str(&key) {
                                    raw_headers.push((name, v.read().print(&graph))); // keys filled in once the URL is known
                                }
                            }
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("headers must be a map")));
                        }
                    }
                }
                if let Some(body_var) = env.stack.pop() {
                    match body_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave empty
                        },
                        Val::Str(str) => {
                            body = Some(Bytes::from(str.to_string()));
                        },
                        Val::Blob(blob) => {
                            body = Some(Bytes::from(blob.clone()));
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("body must be either a string or a blob")));
                        }
                    }
                }
                if let Some(method_var) = env.stack.pop() {
                    match method_var.read().deref() {
                        Val::Void |
                        Val::Null => {
                            // leave as GET
                        },
                        Val::Str(method_val) => {
                            match method_val.to_lowercase().as_str() {
                                "get" => method = Method::GET,
                                "post" => method = Method::POST,
                                "put" => method = Method::PUT,
                                "patch" => method = Method::PATCH,
                                "delete" => method = Method::DELETE,
                                "head" => method = Method::HEAD,
                                "options" => method = Method::OPTIONS,
                                "trace" => method = Method::TRACE,
                                "connect" => method = Method::CONNECT,
                                _ => {
                                    return Err(Error::HttpArgs(format!("method must be one of 'get', 'post', 'put', 'patch', 'delete', 'head', 'options', 'trace', or 'connect'")));
                                }
                            }
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("method must be one of 'get', 'post', 'put', 'patch', 'delete', 'head', 'options', 'trace', or 'connect'")));
                        }
                    }
                }
                if let Some(url_var) = env.stack.pop() {
                    match url_var.read().deref() {
                        Val::Str(url_val) => {
                            url = url_val.to_string();
                        },
                        _ => {
                            return Err(Error::HttpArgs(format!("URL must be a string")));
                        }
                    }
                }

                if !graph.confined_host(&url) {
                    return Err(Error::HttpSendError(format!("{url} is not a host this sealed part may reach")));
                }
                let public_only = graph.http_hosts.is_none() && !graph.http_private;
                if let Some(hosts) = &graph.http_hosts {
                    let allowed = reqwest::Url::parse(&url).is_ok_and(|parsed| host_allowed(&parsed, &Some(hosts.clone())));
                    if !allowed {
                        return Err(Error::HttpSendError(format!("{url} is not an allowed host for this document")));
                    }
                } else if public_only {
                    // any host but the private network: refuse it here with a clear message (DNS is checked when sent)
                    if let Ok(parsed) = reqwest::Url::parse(&url) {
                        if let Err(error) = public_url(&parsed) {
                            return Err(Error::HttpSendError(format!("{url}: {error}, which this document may not reach (the host can allow the private network)")));
                        }
                    }
                }

                // the host's keys (Http::secret) go in header values and the bearer token, for their own hosts only
                let mut keyed = false;
                for (name, value) in raw_headers {
                    let (value, has_key) = fill_secrets(&value, &url, graph)?;
                    keyed |= has_key;
                    if let Ok(value) = value.parse() { // invalid header values are skipped
                        headers.insert(name, value);
                    } else if has_key {
                        return Err(Error::HttpSendError(format!("the header '{name}' isn't a valid header value with its key")));
                    }
                }
                if let Some(token) = bearer.take() {
                    let (token, has_key) = fill_secrets(&token, &url, graph)?;
                    keyed |= has_key;
                    bearer = Some(token);
                }
                if let Some(sign) = sign {
                    // signed as sent: the query goes in the URL first
                    if let Some(pairs) = query.take() {
                        let mut pairs = pairs.into_iter().collect::<Vec<_>>();
                        pairs.sort();
                        let joined = pairs.iter().map(|(key, value)| format!("{}={}", urlencoding::encode(key), urlencoding::encode(value))).collect::<Vec<_>>().join("&");
                        if !joined.is_empty() { url = format!("{url}{}{joined}", if url.contains('?') { '&' } else { '?' }); }
                    }
                    let field = |name: &str| sign.get(&Item::new(Val::Str(name.into()))).map(|value| value.read().print(graph));
                    let Some(key) = field("aws") else {
                        return Err(Error::HttpArgs(format!("sign names how to sign: {{'aws': Http::secret(name), 'region': .., 'service': ..}}")));
                    };
                    let (key, has_key) = fill_secrets(&key, &url, graph)?;
                    keyed |= has_key;
                    let (Some(region), Some(service)) = (field("region"), field("service")) else {
                        return Err(Error::HttpArgs(format!("signing for AWS needs a 'region' and a 'service' (Ex. 'bedrock')")));
                    };
                    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
                    let empty = Bytes::new();
                    let signed = sign::aws_sigv4(method.as_str(), &url, body.as_ref().unwrap_or(&empty), &sign::AwsSign { key: &key, region: &region, service: &service }, &now)
                        .map_err(|error| Error::HttpSendError(error))?;
                    for (name, value) in signed {
                        if let (Ok(name), Ok(value)) = (HeaderName::from_str(&name), value.parse()) { headers.insert(name, value); }
                    }
                }

                let map = crate::runtime::ValRef::new(Val::Map(OrdMap::default())); // the request's results, filled in as it completes
                let request = HTTPRequest {
                    url,
                    method,
                    headers,
                    bearer,
                    body,
                    timeout,
                    query,
                    max,
                    results: map.clone(),
                    waker: waker.clone(),
                    hosts: graph.http_hosts.clone(),
                    public_only,
                    scopes: graph.confined_hosts(),
                    keyed,
                };
                env.stack.push(Variable::refval(map));
                if *streamed {
                    request.open_stream(env, graph, idle);
                } else {
                    request.send(env);
                }
            },
            #[cfg(feature = "http")]
            Self::NextChunk => {
                let Some(mode) = env.stack.pop() else { return Err(Error::StackError) };
                let read = match mode.get() {
                    Val::Null | Val::Void => ReadMode::Bytes,
                    Val::Str(mode) if mode.as_str() == "sse" => ReadMode::Sse,
                    Val::Str(mode) if mode.as_str() == "aws" => ReadMode::Aws,
                    Val::Str(mode) if mode.as_str() == "bytes" => ReadMode::Bytes,
                    _ => return Err(Error::HttpArgs("Http::next's mode is 'sse', 'aws', or null for bytes".into())),
                };
                let Some(response) = env.stack.pop() else { return Err(Error::StackError) };
                let id = match response.get() {
                    Val::Map(map) => match map.get(&Item::new(Val::Str("stream".into()))).map(|item| item.get()) {
                        Some(Val::Num(num)) => num.int() as u64,
                        _ => return Err(Error::HttpArgs("Http::next needs a response from Http::stream".into())),
                    },
                    _ => return Err(Error::HttpArgs("Http::next needs a response from Http::stream".into())),
                };
                match next_chunk(graph, id, read)? {
                    Next::Value(val) => env.stack.push(Variable::val(val)),
                    Next::Wait(waker) => {
                        // sleep until the download has more, then read again
                        let mut instructions = Instructions::default();
                        instructions.push(Arc::new(Base::CtrlSleepRef(waker)));
                        instructions.push(Arc::new(Base::Variable(response)));
                        instructions.push(Arc::new(Base::Variable(mode)));
                        instructions.push(Arc::new(HttpIns::NextChunk));
                        return Ok(Some(instructions));
                    },
                }
            },
            #[cfg(feature = "http")]
            Self::CloseStream => {
                let Some(response) = env.stack.pop() else { return Err(Error::StackError) };
                let mut closed = false;
                if let Val::Map(map) = response.get() {
                    if let Some(Val::Num(num)) = map.get(&Item::new(Val::Str("stream".into()))).map(|item| item.get()) {
                        closed = graph.http_streams.remove(num.int() as u64);
                    }
                }
                env.stack.push(Variable::val(Val::Bool(closed)));
            },

            // Http.parse(response: map, context: obj = self) -> obj
            Self::ParseResponse => {
                let mut context = env.self_ptr();
                if let Some(context_var) = env.stack.pop() {
                    if let Some(obj) = context_var.try_obj() {
                        context = obj;
                    }
                }
                if let Some(response) = env.stack.pop() {
                    match response.read().deref() {
                        Val::Map(response) => {
                            let mut content_type = "stof".to_string();
                            if let Some(ctype) = response.get(&Item::new(Val::Str("content_type".into()))) {
                                content_type = ctype.read().to_string();
                            }
                            if let Some(body) = response.get(&Item::new(Val::Str("bytes".into()))) {
                                match body.read().deref() {
                                    Val::Blob(bytes) => {
                                        graph.binary_import(&content_type, bytes.clone(), Some(context.clone()), &Profile::default())?;
                                        env.stack.push(Variable::val(Val::Obj(context)));
                                    },
                                    _ => {
                                        return Err(Error::HttpSendError(format!("parse response map 'bytes' body must be a blob")));
                                    }
                                }
                            } else {
                                return Err(no_body(response, "Http.parse"));
                            }
                        },
                        _ => {
                            return Err(Error::HttpSendError(format!("parse response must be a map")))
                        }
                    }
                }
            },

            // Http.text(response: map) -> str
            Self::TextBody => {
                if let Some(response) = env.stack.pop() {
                    match response.read().deref() {
                        Val::Map(response) => {
                            if let Some(body) = response.get(&Item::new(Val::Str("bytes".into()))) {
                                match body.read().deref() {
                                    Val::Blob(bytes) => {
                                        if let Ok(res) = str::from_utf8(&bytes) {
                                            env.stack.push(Variable::val(Val::Str(res.into())));
                                        } else {
                                            env.stack.push(Variable::val(Val::Null));
                                        }
                                    },
                                    _ => {
                                        return Err(Error::HttpSendError(format!("text body response map 'bytes' value must be a blob")));
                                    }
                                }
                            } else {
                                return Err(no_body(response, "Http.text"));
                            }
                        },
                        _ => {
                            return Err(Error::HttpSendError(format!("text body response must be a map")))
                        }
                    }
                }
            },

            // Http.size(response: map) -> bytes
            Self::BodySize => {
                if let Some(response) = env.stack.pop() {
                    match response.read().deref() {
                        Val::Map(response) => {
                            if let Some(body) = response.get(&Item::new(Val::Str("bytes".into()))) {
                                match body.read().deref() {
                                    Val::Blob(bytes) => {
                                        env.stack.push(Variable::val(Val::Num(Num::Units(bytes.len() as f64, Units::Bytes))));
                                    },
                                    _ => {
                                        return Err(Error::HttpSendError(format!("blob body size response map 'bytes' value must be a blob")));
                                    }
                                }
                            } else {
                                return Err(no_body(response, "Http.size"));
                            }
                        },
                        _ => {
                            return Err(Error::HttpSendError(format!("blob body size response must be a map")))
                        }
                    }
                }
            },

            // Http.blob(response: map) -> blob
            Self::BlobBody => {
                if let Some(response) = env.stack.pop() {
                    match response.read().deref() {
                        Val::Map(response) => {
                            if let Some(body) = response.get(&Item::new(Val::Str("bytes".into()))) {
                                match body.read().deref() {
                                    Val::Blob(bytes) => {
                                        env.stack.push(Variable::val(Val::Blob(bytes.clone())));
                                    },
                                    _ => {
                                        return Err(Error::HttpSendError(format!("blob body response map 'bytes' value must be a blob")));
                                    }
                                }
                            } else {
                                return Err(no_body(response, "Http.blob"));
                            }
                        },
                        _ => {
                            return Err(Error::HttpSendError(format!("blob body response must be a map")))
                        }
                    }
                }
            },

            // Http.success(response: map) -> bool
            Self::ResponseSuccess => {
                if let Some(response_var) = env.stack.pop() {
                    match response_var.read().deref() {
                        Val::Map(response) => {
                            if let Some(status) = response.get(&Item::new(Val::Str("status".into()))) {
                                match status.read().deref() {
                                    Val::Num(num) => {
                                        let v = num.int();
                                        env.stack.push(Variable::val(Val::Bool(v >= 200 && v < 300)));
                                    },
                                    _ => {
                                        env.stack.push(Variable::val(Val::Bool(false)));
                                    }
                                }
                            } else {
                                env.stack.push(Variable::val(Val::Bool(false)));
                            }
                        },
                        _ => {}
                    }
                }
            },

            // Http.client_error(response: map) -> bool
            Self::ClientError => {
                if let Some(response_var) = env.stack.pop() {
                    match response_var.read().deref() {
                        Val::Map(response) => {
                            if let Some(status) = response.get(&Item::new(Val::Str("status".into()))) {
                                match status.read().deref() {
                                    Val::Num(num) => {
                                        let v = num.int();
                                        env.stack.push(Variable::val(Val::Bool(v >= 400 && v < 500)));
                                    },
                                    _ => {
                                        env.stack.push(Variable::val(Val::Bool(false)));
                                    }
                                }
                            } else {
                                env.stack.push(Variable::val(Val::Bool(false)));
                            }
                        },
                        _ => {}
                    }
                }
            },

            // Http.server_error(response: map) -> bool
            Self::ServerError => {
                if let Some(response_var) = env.stack.pop() {
                    match response_var.read().deref() {
                        Val::Map(response) => {
                            if let Some(status) = response.get(&Item::new(Val::Str("status".into()))) {
                                match status.read().deref() {
                                    Val::Num(num) => {
                                        let v = num.int();
                                        env.stack.push(Variable::val(Val::Bool(v >= 500 && v < 600)));
                                    },
                                    _ => {
                                        env.stack.push(Variable::val(Val::Bool(false)));
                                    }
                                }
                            } else {
                                env.stack.push(Variable::val(Val::Bool(false)));
                            }
                        },
                        _ => {}
                    }
                }
            },
        }
        Ok(None)
    }
}


#[cfg(all(test, feature = "http"))]
mod tests {
    use std::sync::Arc;
    use rustc_hash::FxHashSet;
    use crate::{model::{Graph, Profile, http::host_allowed}, runtime::Val};

    #[test]
    fn host_matching() {
        let hosts = Some(Arc::new(["api.example.com", "localhost:8080"].iter().map(|h| h.to_string()).collect::<FxHashSet<_>>()));
        let allowed = |url: &str| host_allowed(&reqwest::Url::parse(url).unwrap(), &hosts);
        assert!(allowed("https://api.example.com/v1"));
        assert!(allowed("http://API.example.com:9000/v1")); // a host entry allows any port
        assert!(allowed("http://localhost:8080/"));
        assert!(!allowed("http://localhost:3000/"));
        assert!(!allowed("https://example.com/"));
        assert!(!allowed("https://api.example.com.evil.io/"));
        assert!(host_allowed(&reqwest::Url::parse("https://anything.io").unwrap(), &None));
    }

    #[test]
    fn blocked_host_fails_before_sending() {
        let mut graph = Graph::default();
        graph.allow_http_hosts(["api.example.com"]);
        graph.parse_stof_src(r#"
            fn fetch_other() -> str {
                try {
                    await Http::fetch('https://other.example.com/data');
                    return 'sent';
                } catch (error) {
                    return 'blocked';
                }
            }
        "#, None, Profile::default()).unwrap();
        assert_eq!(graph.call("fetch_other", None, vec![]).unwrap(), Val::from("blocked"));
    }

    #[test]
    fn private_addresses_and_names() {
        use crate::model::http::{private_ip, private_name, public_url};
        for ip in ["127.0.0.1", "10.0.0.1", "172.16.5.4", "192.168.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0",
                   "255.255.255.255", "::1", "::", "fd12::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:169.254.169.254"] {
            assert!(private_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            assert!(!private_ip(ip.parse().unwrap()), "{ip}");
        }
        for name in ["localhost", "LOCALHOST.", "app.localhost", "printer.local", "metadata.google.internal", "metadata"] {
            assert!(private_name(name), "{name}");
        }
        assert!(!private_name("api.example.com"));
        assert!(!private_name("internalapi.com"));

        // URLs are parsed the WHATWG way, so other ways of writing an address are caught too
        for url in ["http://127.0.0.1:8080/", "http://2130706433/", "http://0x7f.1/", "http://[::1]/", "http://localhost/",
                    "http://169.254.169.254/computeMetadata/v1/", "http://metadata.google.internal/"] {
            assert!(public_url(&reqwest::Url::parse(url).unwrap()).is_err(), "{url}");
        }
        assert!(public_url(&reqwest::Url::parse("https://api.example.com/v1").unwrap()).is_ok());
    }

    #[test]
    fn dns_keeps_only_public_addresses() {
        use reqwest::dns::Resolve;
        let resolving = super::PublicDns.resolve("localhost".parse().unwrap());
        let runtime = std::thread::spawn(move || {
            #[cfg(feature = "tokio")]
            { tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(resolving).is_err() }
            #[cfg(not(feature = "tokio"))]
            { let _ = resolving; true }
        });
        assert!(runtime.join().unwrap(), "localhost resolves to loopback, so nothing is left");
    }

    /// A server on this machine that answers every request with "hi".
    fn local_server() -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nhi");
            }
        });
        port
    }

    fn fetch_local(graph: &mut Graph, port: u16) -> Val {
        graph.parse_stof_src(&format!(r#"
            fn fetch_local() -> str {{
                try {{
                    const res = await Http::fetch('http://127.0.0.1:{port}/');
                    if (res.get('error')) return `error: ${{res.get('error')}}`;
                    return Http::text(res);
                }} catch (error, message) {{
                    return `blocked: ${{message}}`;
                }}
            }}
        "#), None, Profile::default()).unwrap();
        graph.call("fetch_local", None, vec![]).unwrap()
    }

    #[test]
    fn any_host_but_the_private_network() {
        let port = local_server();

        let mut graph = Graph::default();
        graph.allow_http();
        let res = fetch_local(&mut graph, port).to_string();
        assert!(res.starts_with("blocked") && res.contains("private network"), "{res}");

        let mut graph = Graph::default();
        graph.allow_http();
        graph.allow_private_network();
        assert_eq!(fetch_local(&mut graph, port), Val::from("hi"));

        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1"]); // listing it allows it
        assert_eq!(fetch_local(&mut graph, port), Val::from("hi"));
    }


    /// What a scripted server sends back: a status line, headers, then body chunks, each after a pause (ms). The
    /// body ends when the connection closes (no content-length), so chunks arrive as they're written.
    pub(super) struct Reply {
        pub status: &'static str,
        pub headers: Vec<String>,
        pub chunks: Vec<(Vec<u8>, u64)>,
    }
    impl Reply {
        pub fn ok(body: &str) -> Self {
            Self { status: "200 OK", headers: vec![], chunks: vec![(body.as_bytes().to_vec(), 0)] }
        }
        pub fn redirect(to: &str) -> Self {
            Self { status: "302 Found", headers: vec![format!("location: {to}")], chunks: vec![] }
        }
    }

    /// A server on this machine that answers each request with `reply(request head)`, and records every request
    /// head it got (method, path, and headers).
    pub(super) fn script_server(reply: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (u16, Arc<parking_lot::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let record = seen.clone();
        let reply = Arc::new(reply);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let record = record.clone();
                let reply = reply.clone();
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut buf) {
                            Ok(1) => head.push(buf[0]),
                            _ => return,
                        }
                    }
                    let head = String::from_utf8_lossy(&head).to_string();
                    let length = head.lines()
                        .find_map(|line| line.to_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    let mut body = vec![0u8; length];
                    let _ = stream.read_exact(&mut body);
                    record.lock().push(head.clone());
                    let out = reply(&head);
                    let mut start = format!("HTTP/1.1 {}\r\nconnection: close\r\n", out.status);
                    for header in &out.headers { start.push_str(header); start.push_str("\r\n"); }
                    start.push_str("\r\n");
                    if stream.write_all(start.as_bytes()).is_err() { return; }
                    let _ = stream.flush();
                    for (chunk, pause) in out.chunks {
                        if pause > 0 { std::thread::sleep(std::time::Duration::from_millis(pause)); }
                        if stream.write_all(&chunk).is_err() { return; }
                        let _ = stream.flush();
                    }
                });
            }
        });
        (port, seen)
    }

    /// Run one Stof function (the first in `src`) with this graph and give its result.
    pub(super) fn run(graph: &mut Graph, src: &str) -> Val {
        graph.parse_stof_src(src, None, Profile::default()).unwrap();
        let name = src.split("fn ").nth(1).and_then(|rest| rest.split('(').next()).unwrap().trim().to_string();
        graph.call(&name, None, vec![]).unwrap()
    }

    fn keyed_graph(port: u16) -> Graph {
        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1", "localhost"]);
        graph.http_secret("api", "sk-123", [format!("127.0.0.1:{port}")]);
        graph
    }

    #[test]
    fn secret_goes_in_headers_for_its_host() {
        let (port, seen) = script_server(|_| Reply::ok("hi"));
        let mut graph = keyed_graph(port);
        let res = run(&mut graph, &format!(r#"
            fn keyed() -> str {{
                const placeholder = Http::secret('api');
                const res = await Http::fetch('http://127.0.0.1:{port}/', headers = {{ 'x-api-key': placeholder, 'x-note': 'key=' + placeholder }});
                const bearer = await Http::fetch('http://127.0.0.1:{port}/b', bearer = Http::secret('api'));
                `${{placeholder}} ${{Http::text(res)}} ${{Http::text(bearer)}}`
            }}
        "#));
        // code only ever has the placeholder
        assert_eq!(res, Val::from("{{stof.secret:api}} hi hi"));
        let seen = seen.lock();
        assert!(seen[0].contains("x-api-key: sk-123\r\n"), "{}", seen[0]);
        assert!(seen[0].contains("x-note: key=sk-123\r\n"), "a placeholder inside a value is filled too: {}", seen[0]);
        assert!(seen[1].contains("authorization: Bearer sk-123\r\n"), "{}", seen[1]);
    }

    #[test]
    fn secret_refused_for_other_hosts() {
        let (port, seen) = script_server(|_| Reply::ok("hi"));
        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1"]);
        graph.http_secret("api", "sk-123", ["api.example.com"]);
        let res = run(&mut graph, &format!(r#"
            fn elsewhere() -> str {{
                try {{ await Http::fetch('http://127.0.0.1:{port}/', headers = {{ 'x-api-key': Http::secret('api') }}); 'sent' }}
                catch (e, message) {{ message }}
            }}
        "#)).to_string();
        assert!(res.contains("the key 'api' may not go to"), "{res}");
        assert!(!res.contains("sk-123"), "the error never shows the key: {res}");

        let res = run(&mut graph, &format!(r#"
            fn unknown() -> str {{
                try {{ await Http::fetch('http://127.0.0.1:{port}/', bearer = Http::secret('nope')); 'sent' }}
                catch (e, message) {{ message }}
            }}
        "#)).to_string();
        assert!(res.contains("no key named 'nope'"), "{res}");
        assert!(seen.lock().is_empty(), "nothing was sent");

        let res = run(&mut graph, r#"fn bad_name() -> str { try { Http::secret('a b') } catch (e, message) { message } }"#).to_string();
        assert!(res.contains("isn't a key name"), "{res}");
    }

    #[test]
    fn secret_follows_redirects_only_on_its_host() {
        let (other, other_seen) = script_server(|_| Reply::ok("other"));
        let (port, seen) = script_server(move |head| {
            if head.starts_with("GET /away ") { Reply::redirect(&format!("http://localhost:{other}/")) }
            else if head.starts_with("GET /here ") { Reply::redirect("/landed") }
            else { Reply::ok("landed") }
        });
        let mut graph = keyed_graph(port);
        let res = run(&mut graph, &format!(r#"
            fn redirects() -> str {{
                const here = await Http::fetch('http://127.0.0.1:{port}/here', headers = {{ 'x-api-key': Http::secret('api') }});
                const away = await Http::fetch('http://127.0.0.1:{port}/away', headers = {{ 'x-api-key': Http::secret('api') }});
                const plain = await Http::fetch('http://127.0.0.1:{port}/away');
                `${{Http::text(here)}} | ${{away.get('error') ?? 'followed'}} | ${{Http::text(plain)}}`
            }}
        "#)).to_string();
        let parts: Vec<&str> = res.split(" | ").collect();
        assert_eq!(parts[0], "landed", "{res}");
        assert!(parts[1].contains("another host, with a key from Http::secret"), "{res}");
        assert_eq!(parts[2], "other", "a request without a key follows redirects as before: {res}");
        let seen = seen.lock();
        assert!(seen.iter().any(|head| head.starts_with("GET /landed ") && head.contains("x-api-key: sk-123")), "same-host redirect keeps the key");
        let other_seen = other_seen.lock();
        assert_eq!(other_seen.len(), 1, "only the request without a key reached the other host");
        assert!(!other_seen[0].contains("sk-123"));
    }

    #[test]
    fn document_secret_goes_to_its_host() {
        let (port, seen) = script_server(|_| Reply::ok("hi"));
        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1"]);
        let res = run(&mut graph, &format!(r#"
            fn own() -> str {{
                const placeholder = Http::secret('own', 'sk-doc-1', ['127.0.0.1:{port}']);
                await Http::fetch('http://127.0.0.1:{port}/', bearer = Http::secret('own'));
                Http::secret('own', 'sk-doc-2', ['127.0.0.1:{port}']); // its own key, replaced
                await Http::fetch('http://127.0.0.1:{port}/', headers = {{ 'x-api-key': placeholder }});
                placeholder
            }}
        "#));
        assert_eq!(res, Val::from("{{stof.secret:own}}"), "the placeholder, as for a host's key");
        let seen = seen.lock();
        assert!(seen[0].contains("authorization: Bearer sk-doc-1\r\n"), "{}", seen[0]);
        assert!(seen[1].contains("x-api-key: sk-doc-2\r\n"), "{}", seen[1]);
        assert!(graph.http_secrets.as_ref().unwrap().get("own").unwrap().document);
    }

    #[test]
    fn document_secret_keeps_its_hosts() {
        let (port, seen) = script_server(|_| Reply::ok("hi"));
        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1"]);
        let res = run(&mut graph, &format!(r#"
            fn elsewhere() -> str {{
                Http::secret('own', 'sk-doc', ['api.example.com']);
                try {{ await Http::fetch('http://127.0.0.1:{port}/', bearer = Http::secret('own')); 'sent' }}
                catch (e, message) {{ message }}
            }}
        "#)).to_string();
        assert!(res.contains("the key 'own' may not go to") && !res.contains("sk-doc"), "{res}");
        assert!(seen.lock().is_empty(), "nothing was sent");

        for (call, expected) in [
            ("Http::secret('own', 'sk-doc')", "needs the hosts it may go to"),
            ("Http::secret('own', 'sk-doc', [])", "needs the hosts it may go to"),
            ("Http::secret('own', 'sk-doc', [42])", "must be host names"),
        ] {
            let res = run(&mut graph, &format!("fn bad() -> str {{ try {{ {call}; 'given' }} catch (e, message) {{ message }} }}")).to_string();
            assert!(res.contains(expected), "{call}: {res}");
        }
    }

    #[test]
    fn host_secret_wins() {
        let (port, seen) = script_server(|_| Reply::ok("hi"));
        let mut graph = keyed_graph(port);
        run(&mut graph, &format!(r#"
            fn shadow() {{
                Http::secret('api', 'sk-doc', ['127.0.0.1:{port}']);
                await Http::fetch('http://127.0.0.1:{port}/', bearer = Http::secret('api'));
            }}
        "#));
        assert!(seen.lock()[0].contains("authorization: Bearer sk-123\r\n"), "the host's key, not the document's");
        assert!(!graph.http_secrets.as_ref().unwrap().get("api").unwrap().document);

        // and a host's key replaces a document's
        run(&mut graph, &format!(r#"fn own() {{ Http::secret('later', 'sk-doc', ['127.0.0.1:{port}']); }}"#));
        graph.http_secret("later", "sk-host", [format!("127.0.0.1:{port}")]);
        run(&mut graph, &format!(r#"fn again() {{ Http::secret('later', 'sk-doc', ['127.0.0.1:{port}']); await Http::fetch('http://127.0.0.1:{port}/', bearer = Http::secret('later')); }}"#));
        assert!(seen.lock()[1].contains("authorization: Bearer sk-host\r\n"), "{}", seen.lock()[1]);
    }

    #[test]
    fn confined_part_cant_give_secrets() {
        let mut graph = Graph::default();
        graph.allow_http_hosts(["api.example.com"]);
        let res = run(&mut graph, r#"
            fn confined() -> str {
                seal(self.plugin, hosts = ['api.example.com']);
                self.plugin.give()
            }
            plugin: {
                fn give() -> str {
                    try { Http::secret('own', 'sk-plugin', ['api.example.com']); 'given' }
                    catch (e, message) { message }
                }
            }
        "#).to_string();
        assert!(res.contains("a confined sealed part can't give keys"), "{res}");
        assert!(graph.http_secrets.is_none(), "no key");
    }

    #[test]
    fn secret_never_printed() {
        let mut graph = Graph::default();
        graph.http_secret("api", "sk-123", ["api.example.com"]);
        assert!(!format!("{:?}", graph.http_secrets).contains("sk-123"));
        assert!(graph.remove_http_secret("api"));
        assert!(!graph.remove_http_secret("api"));
    }


    fn local_graph() -> Graph {
        let mut graph = Graph::default();
        graph.allow_http_hosts(["127.0.0.1"]);
        graph
    }

    fn chunks(parts: &[(&str, u64)]) -> Vec<(Vec<u8>, u64)> {
        parts.iter().map(|(text, pause)| (text.as_bytes().to_vec(), *pause)).collect()
    }

    #[test]
    fn stream_reads_chunks_as_they_arrive() {
        let (port, _) = script_server(|_| Reply { status: "200 OK", headers: vec!["content-type: text/plain".into()], chunks: chunks(&[("ab", 0), ("cd", 60), ("ef", 60)]) });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn read_all() -> str {{
                const resp = await Http::stream('http://127.0.0.1:{port}/');
                let body = '';
                let parts = 0;
                loop {{
                    const chunk = await Http::next(resp);
                    if (chunk == null) break;
                    body += chunk as str;
                    parts += 1;
                }}
                const again = await Http::next(resp);   // ended: null from now on
                `${{resp['status']}} ${{resp['ok']}} ${{resp['content_type']}} ${{resp.contains('bytes')}} ${{body}} ${{parts >= 2}} ${{again == null}}`
            }}
        "#));
        assert_eq!(res, Val::from("200 true text/plain false abcdef true true"));
        assert!(graph.http_streams.is_empty(), "an ended stream closes");
    }

    #[test]
    fn stream_server_sent_events() {
        // events cut mid-line and mid-field, with a comment and a CRLF event
        let (port, _) = script_server(|_| Reply { status: "200 OK", headers: vec!["content-type: text/event-stream".into()], chunks: chunks(&[
            ("event: start\ndata: {\"n\":", 0), ("1}\n\n: ping\n\nda", 30), ("ta: two\r\ndata: lines\r\n\r\n", 30), ("event: stop\ndata: end\n\n", 30),
        ]) });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn events() -> str {{
                const resp = await Http::stream('http://127.0.0.1:{port}/', 'post', '{{}}');
                const seen = [];
                loop {{
                    const ev = await Http::next(resp, 'sse');
                    if (ev == null) break;
                    seen.push_back(`${{ev['event']}}=${{ev['data']}}`);
                }}
                seen.join('|')
            }}
        "#));
        assert_eq!(res, Val::from("start={\"n\":1}|message=two\nlines|stop=end"));
    }

    #[test]
    fn stream_close_stops_the_download() {
        let (port, _) = script_server(|_| Reply { status: "200 OK", headers: vec![], chunks: chunks(&[("first", 0), ("late", 3000)]) });
        let mut graph = local_graph();
        let start = std::time::Instant::now();
        let res = run(&mut graph, &format!(r#"
            fn first_only() -> str {{
                const resp = await Http::stream('http://127.0.0.1:{port}/');
                const first = await Http::next(resp) as str;
                const closed = Http::close(resp);
                `${{first}} ${{closed}} ${{Http::close(resp)}} ${{(await Http::next(resp)) == null}}`
            }}
        "#));
        assert_eq!(res, Val::from("first true false true"));
        assert!(start.elapsed() < std::time::Duration::from_millis(2000), "didn't wait for the rest: {:?}", start.elapsed());
        assert!(graph.http_streams.is_empty());
    }

    #[test]
    fn stream_limits() {
        let (port, _) = script_server(|head| {
            if head.starts_with("GET /slow ") { Reply { status: "200 OK", headers: vec![], chunks: chunks(&[("a", 0), ("b", 800)]) } }
            else { Reply { status: "200 OK", headers: vec![], chunks: chunks(&[(&"x".repeat(64), 0), (&"y".repeat(64), 20)]) } }
        });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn limits() -> str {{
                const slow = await Http::stream('http://127.0.0.1:{port}/slow', idle = 150ms);
                let idle = '';
                try {{ loop {{ if ((await Http::next(slow)) == null) break; }} }} catch (e, message) {{ idle = message; }}

                const big = await Http::stream('http://127.0.0.1:{port}/big', max = 100bytes);
                let max = '';
                try {{ loop {{ if ((await Http::next(big)) == null) break; }} }} catch (e, message) {{ max = message; }}
                `${{idle}} || ${{max}} || ${{(await Http::next(big)) == null}}`
            }}
        "#)).to_string();
        let parts: Vec<&str> = res.split(" || ").collect();
        #[cfg(feature = "tokio")]
        assert!(parts[0].contains("idle"), "{res}");
        assert!(parts[1].contains("larger than 100 bytes"), "{res}");
        assert_eq!(parts[2], "true", "a failed stream is closed: {res}");
        assert!(graph.http_streams.is_empty());
    }

    #[test]
    fn stream_errors_and_hosts() {
        let (port, seen) = script_server(|_| Reply { status: "404 Not Found", headers: vec![], chunks: chunks(&[("no such thing", 0)]) });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn errors() -> str {{
                const resp = await Http::stream('http://127.0.0.1:{port}/');
                const body = await Http::next(resp) as str;
                let blocked = '';
                try {{ await Http::stream('http://example.com/'); }} catch (e, message) {{ blocked = message; }}
                let wrong = '';
                try {{ await Http::next(map()); }} catch (e, message) {{ wrong = message; }}
                let fetched = '';
                try {{ await Http::next(await Http::fetch('http://127.0.0.1:{port}/')); }} catch (e, message) {{ fetched = message; }}
                `${{resp['status']}} ${{resp['ok']}} ${{body}} | ${{blocked}} | ${{wrong}} | ${{fetched}}`
            }}
        "#)).to_string();
        let parts: Vec<&str> = res.split(" | ").collect();
        assert_eq!(parts[0], "404 false no such thing", "an error status still has its body: {res}");
        assert!(parts[1].contains("not an allowed host"), "{res}");
        assert!(parts[2].contains("needs a response from Http::stream"), "{res}");
        assert!(parts[3].contains("needs a response from Http::stream"), "{res}");
        assert_eq!(seen.lock().len(), 2, "the blocked host got nothing");
    }

    #[test]
    fn stream_with_a_key_and_across_processes() {
        let (port, seen) = script_server(|_| Reply { status: "200 OK", headers: vec![], chunks: chunks(&[("data: hi\n\n", 0), ("data: there\n\n", 30)]) });
        let mut graph = keyed_graph(port);
        graph.parse_stof_src(&format!(r#"
            async fn open() -> map {{
                await Http::stream('http://127.0.0.1:{port}/', headers = {{ 'x-api-key': Http::secret('api') }})
            }}
            fn handoff() -> str {{
                const a = await self.open();   // opened by another process in this call
                const b = await self.open();
                const one = await Http::next(a, 'sse');
                const two = await Http::next(b, 'sse');
                const three = await Http::next(a, 'sse');
                `${{one['data']}} ${{two['data']}} ${{three['data']}}`
            }}
        "#), None, Profile::default()).unwrap();
        let res = graph.call("handoff", None, vec![]).unwrap();
        assert_eq!(res, Val::from("hi hi there"));
        assert!(seen.lock().iter().all(|head| head.contains("x-api-key: sk-123")));
    }

    #[test]
    /// A call that returns leaves its streams open for later calls to read (Ex. ai.forward, then ai.forward_next); a
    /// call that fails closes its own.
    fn stream_outlives_a_call_that_returns() {
        let (port, _) = script_server(|_| Reply { status: "200 OK", headers: vec![], chunks: chunks(&[("a", 0), ("b", 5000)]) });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn leave_open() -> map {{ await Http::stream('http://127.0.0.1:{port}/') }}
        "#));
        assert!(matches!(res, Val::Map(_)));
        run(&mut graph, "fn another() -> int { 1 }");
        assert_eq!(graph.http_streams.len(), 1, "a later call doesn't close it");
        graph.parse_stof_src("fn read_old(resp: map) -> str { (await Http::next(resp)) as str }", None, Profile::default()).unwrap();
        assert_eq!(graph.call("read_old", None, vec![res]).unwrap(), Val::from("a"), "and can read it");

        graph.parse_stof_src(&format!(r#"
            opened: null
            fn open_then_fail() {{ self.opened = await Http::stream('http://127.0.0.1:{port}/'); throw('failed'); }}
            fn the_opened() -> map {{ self.opened }}
        "#), None, Profile::default()).unwrap();
        assert!(graph.call("open_then_fail", None, vec![]).is_err());
        let opened = graph.call("the_opened", None, vec![]).unwrap();
        graph.parse_stof_src("fn read_gone(resp: map) -> bool { (await Http::next(resp)) == null }", None, Profile::default()).unwrap();
        assert_eq!(graph.call("read_gone", None, vec![opened]).unwrap(), Val::Bool(true), "closed with the call that failed");
    }

    #[test]
    fn stream_slow_reader_gets_everything() {
        // far more chunks than the 64 the stream holds ahead, each written on its own, read slowly
        let parts: Vec<(Vec<u8>, u64)> = (0..300).map(|i| (format!("{i:04}").into_bytes(), if i % 50 == 0 { 2 } else { 0 })).collect();
        let (port, _) = script_server(move |_| Reply { status: "200 OK", headers: vec![], chunks: parts.clone() });
        let mut graph = local_graph();
        let res = run(&mut graph, &format!(r#"
            fn slow() -> str {{
                const resp = await Http::stream('http://127.0.0.1:{port}/');
                let body = '';
                let reads = 0;
                loop {{
                    const chunk = await Http::next(resp);
                    if (chunk == null) break;
                    body += chunk as str;
                    reads += 1;
                    if (reads % 20 == 0) sleep(5ms);
                }}
                `${{body.len()}} ${{body.substring(0, 8)}} ${{body.substring(1192, 1200)}}`
            }}
        "#));
        assert_eq!(res, Val::from("1200 00000001 02980299"));
    }

    #[test]
    fn stopping_a_call_closes_its_stream() {
        let ticks: Vec<(Vec<u8>, u64)> = (0..200).map(|_| (b"data: tick\n\n".to_vec(), 50)).collect();
        let (port, _) = script_server(move |_| Reply { status: "200 OK", headers: vec![], chunks: ticks.clone() });
        let mut graph = local_graph();
        graph.parse_stof_src(&format!(r#"
            fn forever() -> int {{
                const resp = await Http::stream('http://127.0.0.1:{port}/');
                let n = 0;
                loop {{ if ((await Http::next(resp, 'sse')) == null) break; n += 1; }}
                n
            }}
        "#), None, Profile::default()).unwrap();
        let stop = crate::runtime::CallToken::default();
        let handle = stop.clone();
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(200)); handle.stop(); });
        let start = std::time::Instant::now();
        let res = crate::runtime::Runtime::call_stoppable(&mut graph, "forever", vec![], Some(stop)).unwrap();
        assert_eq!(res, Val::Void);
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
        graph.http_streams.prune();
        assert!(graph.http_streams.is_empty(), "the stopped call's stream closed");
    }
}
