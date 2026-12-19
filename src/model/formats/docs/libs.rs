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

use arcstr::literal;
use crate::model::Graph;


/// Insert library documentation for each library.
pub fn insert_lib_documentation(graph: &mut Graph) {
    std_lib(graph);
    num_lib(graph);
    str_lib(graph);
    prompt_lib(graph);
    ver_lib(graph);
    blob_lib(graph);
    fn_lib(graph);
    obj_lib(graph);
    data_lib(graph);
    list_lib(graph);
    set_lib(graph);
    map_lib(graph);
    tup_lib(graph);
    
    md_lib(graph);
    time_lib(graph);
    key_lib(graph);
    keyring_lib(graph);
    fs_lib(graph);
    http_lib(graph);
    pdf_lib(graph);
    image_lib(graph);
}

/// Std.
fn std_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Std"), 
r#"# Standard Library (Std)
Functions in the 'Std' library are foundational to Stof and therefore do not requre one to explicitly reference 'Std' when calling them. Within the standard library, you'll find functions for asserting values, printing to the console, throwing errors, putting processes to sleep, etc. Note for advanced users that it is possible to extend or modify this library as needed.

## Example Usage
```rust
#[main]
fn main() {
    Std::pln("printing a line");
    pln("printing another line"); // no 'Std' needed for this library
}
```
"#.into());
}

/// Num.
fn num_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Num"), 
r#"# Number Library (Num)
Library for manipulating and using numbers, automatically linked to the number types (int, float, & units).

## Example Usage
```rust
#[main]
fn main() {
    assert_eq(Num::abs(-23), 23);

    const val = -5;
    assert_eq(val.abs(), 5);
}
```
"#.into());
}

/// Str.
fn str_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Str"), 
r#"# String Library (Str)
Library for manipulating strings, automatically linked to the 'str' type.

## Example Usage
```rust
#[main]
fn main() {
    assert_eq("hello, world".split(", "), ['hello', 'world']);
}
```
"#.into());
}

/// Prompt.
fn prompt_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Prompt"), 
r#"# Prompt Library (Prompt)
Library for the prompt type, which is a tree of strings that is helpful when working with AI workflows.

## Example Usage
```rust
#[main]
fn main() {
    const p = prompt("hello, world", "msg");
    assert_eq(p as str, "<msg>hello, world</msg>");
}
```
"#.into());
}

/// Ver.
fn ver_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Ver"), 
r#"# Semantic Version Library (Ver)
Library for working with semantic versioning. Versions are a base type in Stof (ver), and they follow semver.org:

- **Order:** comparisons use semver precedence: major, minor, and patch as numbers, then a pre-release before its release (`1.0.0-rc.1 < 1.0.0`), its dot-separated identifiers compared numbers as numbers, below words. Build metadata doesn't count for `<`, `>`, `<=`, and `>=`; `==` also compares it.
- **Strings:** a string compares with a version as a version (`1.2.3 == '1.2.3'`), and casts to one (`'v1.2.3' as ver`: a leading `v` is fine, as tags have it).
- **Wildcards:** a part can be `*` (`'1.2.*' as ver`, or `x`), which compares equal to any number.
- **Requirements:** `ver.matches('^1.2')`, as Cargo's (`^`, `~`, `=`, `>`, `>=`, `<`, `<=`, `*`, separated by commas); `ver.compatible(other)`; and `bump_major`, `bump_minor`, `bump_patch`.

## Example Usage
```rust
#[main]
fn main() {
    const version = 1.2.3;
    assert_eq(version.major(), 1);
    assert_eq(version.minor(), 2);
    assert_eq(version.patch(), 3);
    assert_eq(version as str, "1.2.3");
}
```
"#.into());
}

/// Blob.
fn blob_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Blob"), 
r#"# Blob Library (Blob)
Library for working with binary blobs (Vec\<u8> or Uint8Array), linked to the 'blob' type. Useful when working with web APIs, raw binary data, and in exchange scenarios between formats (see "blobify" in the Std library for more details).
"#.into());
}

/// Fn.
fn fn_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Fn"), 
r#"# Function Library (Fn)
Library for working with and calling functions, linked to the 'fn' type.

## Example Usage
```rust
#[main]
fn main() {
    const f = ():str => 'hello';
    assert_eq(Fn::call(f), 'hello');
    assert_eq(f.call(), 'hello');
    assert_eq(f(), 'hello');
}
```
"#.into());
}

/// Obj.
fn obj_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Obj"), 
r#"# Object Library (Obj)
Library that is linked to the 'obj' type.

## Example Usage
```rust
#[main]
fn main() {
    const o = new {};
    assert_eq(Obj::parent(o), self);
    assert_eq(o.parent(), self);
}
```
"#.into());
}

/// Data.
fn data_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Data"), 
r#"# Data Library (Data)
Library for working with opaque data pointers. If referenced explicitely, will work with custom data also, like PDFs, Images, etc.

## Example Usage
```rust
fn hi() -> str { 'hi' }

#[test]
fn main() {
    const o = new {};
    
    const func = self.hi;
    const dta = func.data();
    dta.attach(o);
    
    assert_eq(o.hi(), 'hi');
}
```
"#.into());
}

/// List.
fn list_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("List"), 
r#"# List Library (List)
Library linked to the 'list' type.

## Example Usage
```rust
#[main]
fn main() {
    const array = [1, 2, 3];
    assert_eq(array.len(), 3);
    assert_eq(List::len(array), 3);
}
```
"#.into());
}

/// Set.
fn set_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Set"), 
r#"# Set Library (Set)
Library linked to the 'set' type.

## Example Usage
```rust
#[main]
fn main() {
    const a = {1, 2, 3};
    assert_eq(a.len(), 3);
    assert_eq(Set::len(a), 3);
}
```
"#.into());
}

/// Map.
fn map_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Map"), 
r#"# Map Library (Map)
Library linked to the 'map' type. Maps are ordered by keys.

## Example Usage
```rust
#[main]
fn main() {
    const a = {1: 'hi'};
    assert_eq(a.len(), 1);
    assert_eq(Map::len(a), 1);
}
```
"#.into());
}

/// Tup.
fn tup_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Tup"), 
r#"# Tuple Library (Tup)
Library linked with the tuple type.

## Example Usage
```rust
#[main]
fn main() {
    const a = (1, 2);
    assert_eq(a[0], 1);
    assert_eq(a.at(1), 2);
    assert_eq(Tup::at(a, 1), 2);
}
```
"#.into());
}

/// Md.
fn md_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Md"), 
r#"# Markdown Library (Md)
Helper functions for common markdown operations, like turning Md strings into HTML strings.
"#.into());
}

/// Time.
fn time_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Time"), 
r#"# Time Library (Time)
Functions for working with time. Requires the "system" feature flag to be enabled. Includes timestamps (Time::now()) as well as common time formats (like RFC-3339) that are used in APIs and across systems.

## Example Usage
```rust
#[main]
fn main() {
    const now = Time::now(); // default units are ms
    sleep(50ms);
    pln(Time::diff(now) as seconds); // having units is really nice
}
```
"#.into());
}

/// Key.
fn key_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Key"), 
r#"# Key Library (Key)
Signatures: prove who wrote something, and that it hasn't changed. Make a secret key (`Key::generate`), share its public key (`Key::public`), sign the exact bytes of a message (`Key::sign`), and check a signature (`Key::verify`). Ed25519, with keys and signatures as base64 strings, so they travel in JSON, environment variables, and headers. Hosts have the same functions (`StofDoc.sign`, `Doc.sign`, `stof::model::seal::sign`), so a signature made in one place checks in any other.

Every signature is made under a context, a short name for what it's for (Ex. "orders/v1"), and only verifies under that same context. A seal signature is a signature over a part's digest (`digest(obj)`) under the context "stof/seal", which hosts check with `doc.seal(path, { publicKey, signature })`.

Keys for signing are separate from Age keys (which encrypt): use both to send something only one reader can open and that they know came from you.

## Example Usage
```rust
#[main]
fn main() {
    const secret = Key::generate();       // keep this one secret
    const public = Key::public(secret);   // share this one

    const order = '{"item":"lamp","qty":2}';
    const signature = Key::sign(secret, 'orders/v1', order);

    pln(Key::verify(public, 'orders/v1', order, signature));                    // true
    pln(Key::verify(public, 'orders/v1', order.replace('2', '20'), signature)); // false: changed
    pln(Key::verify(public, 'refunds/v1', order, signature));                   // false: another purpose
}
```
"#.into());
}

/// Keyring.
fn keyring_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Keyring"),
r#"# Keyring Library (Keyring)
One secret for many keys: a keyring is the keys for HTTP requests (`Http::secret`), each with the hosts it may go to, sealed into one line of text (`stof-keyring-1:...`). Any one of the unlock keys it was sealed to opens it. Keep the keyring and the unlock keys in different places (Ex. the keyring in a server's environment, the unlock keys in a policy a service sends it): neither gives a key alone, and removing an unlock key from where it's kept stops the keyring opening with it.

Make unlock keys (`Keyring::generate`) and share their public halves (`Keyring::public`). Seal keys to those (`Keyring::seal`) where the keys already are, so they never pass through the service that keeps the unlock keys. Open a keyring (`Keyring::open`) to give the document its keys: code uses them with `Keyring::secret(name)` (the same as `Http::secret(name)`) and never sees them. Hosts open keyrings too (`Graph::http_keyring`, `StofDoc.keyring`, `Doc.keyring`), as the host's own keys.

Unlock keys are age post-quantum identities (hybrid ML-KEM-768 and X25519). A keyring is about 2KB bigger for each unlock key it's sealed to (about 4.5KB for two). Adding an unlock key means sealing the keyring again, so seal to a spare. Opening a keyring reads it as data only: it never runs code. Requires the "age_encrypt" feature (the JavaScript SDK and the Python package have it).

## Example Usage
```rust
#[main]
fn main() {
    const unlock = Keyring::generate();             // kept apart from the keyring
    const spare = Keyring::generate();              // for when the first is replaced
    const keyring = Keyring::seal([Keyring::public(unlock), Keyring::public(spare)], {
        'openai': { 'key': 'sk-openai', 'hosts': ['api.openai.com'] },
    });

    pln(Keyring::open(keyring, [unlock]));          // ['openai']
    const placeholder = Keyring::secret('openai');  // the key goes in its place, for api.openai.com only
}
```
"#.into());
}

/// fs.
fn fs_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("fs"), 
r#"# File System Library (fs)
Functions for working with the file system. Off by default: documents are sandboxed until the host opts in with `allow_system()` (Rust, Python), which also enables `env` functions and file imports. Requires the "system" feature. The `stof` CLI enables it.
"#.into());
}

/// Http.
fn http_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Http"), 
r#"# HTTP Network Library (Http)
Functions for working with HTTP calls over a system network connection (async fetch, etc.). Off by default: the host opts in with `allow_http()` (Rust, Python) or `doc.allowHttp()` (JS), or allows only some hosts with `allow_http_hosts([...])` / `doc.allowHttp([...])`. Allowing any host means any public host: this machine and private networks (localhost, 10.x, 192.168.x, 169.254.x where cloud metadata services live, `*.internal`, ...) stay off limits, checked on every redirect too, unless the host lists them or calls `allow_private_network()` (Rust, Python) / `doc.allowPrivateNetwork()` (JS). Requires the "http" feature (native builds). The `stof` CLI enables it.

## Thread Pool
This library adds a thread pool in the background for processing HTTP requests, allowing Stof to keep running while requests are executed separately. Asyncronous fetch requests will create a new Stof process, which will wait for the thread pool to execute the request before returning a map with the response data. You can then await this response map when you need it, which significantly increases performance by enabling parallel HTTP requests.

## Streams
`Http::stream` returns as soon as the response's status and headers are in, and `Http::next` reads the body as it arrives: chunks of bytes, or server-sent events (Ex. a model's answer). A slow reader slows the download instead of filling memory, and a stream closes when it ends, with `Http::close`, or with a call that opened it and failed (a call that returns leaves it open for later calls).

## Keys
The host can give a document keys (Ex. API keys) that its code uses but never reads: `Http::secret(name)` is a placeholder, and the host puts the key in its place in a request's headers or `bearer`, only for the hosts it gave that key for (`secret(name, key, hosts)` in every host). A document can give its own keys too, Ex. from the environment when the CLI runs it: `Http::secret(name, key, hosts)`. The host's key with the same name wins.
"#.into());
}

/// Pdf.
fn pdf_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Pdf"), 
r#"# PDF Library (Pdf)
Functions for working with PDF files, loaded into Stof via the custom Data<Pdf> type. Requires the "pdf" feature flag to be enabled.
"#.into());
}

/// Image.
fn image_lib(graph: &mut Graph) {
    graph.insert_libdoc(literal!("Image"), 
r#"# Image Library (Image)
Functions for working with images, loaded into Stof via the custom Data<Image> type. This can be done with several image formats. Requires the "image" feature flag to be enabled.
"#.into());
}
