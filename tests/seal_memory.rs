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

//! A sealed part's memory limit (`SealOptions::memory`), with the counting allocator installed like the JavaScript and
//! Python builds: what a part keeps from one call to the next counts, where the call's own budget starts over.

use stof::model::{Graph, Profile, SealOptions};
use stof::runtime::{Runtime, Val, memory};

// the JavaScript and Python builds install it themselves
#[cfg(not(any(feature = "js", feature = "py")))]
#[global_allocator]
static ALLOC: memory::StofAlloc = memory::StofAlloc;

const MB: usize = 1024 * 1024;

/// A document with `part` parsed as untrusted source and sealed with a memory limit.
fn sealed(part: &str, limit: usize, options: SealOptions) -> Graph {
    let mut graph = Graph::default();
    graph.quiet(true);
    graph.max_execution_time = None; // slow on a busy machine
    graph.parse_stof_src("part: {}\nshared: { items: [] }\nstore: { items: [] fn keep(item: str) { self.items.push_back(item); } }", None, Profile::default()).unwrap();
    let node = graph.find_node_named("root.part", None).unwrap();
    graph.parse_stof_src(part, Some(node.clone()), Profile::untrusted()).unwrap();
    graph.seal_with(&node, &SealOptions { reads: Some(vec![]), memory: Some(limit), ..options }).unwrap();
    graph
}

fn call(graph: &mut Graph, path: &str) -> Result<Val, String> {
    Runtime::call(graph, path, vec![]).map_err(|error| error.to_string())
}

/// Call until it fails: how many calls went through, and the error.
fn until_it_fails(graph: &mut Graph, path: &str, most: usize) -> (usize, String) {
    for count in 0..most {
        if let Err(error) = call(graph, path) { return (count, error); }
    }
    panic!("{path} still ran after {most} calls");
}

#[test]
/// Code that keeps a little more each call is stopped, however little: here each way a part can keep things.
fn what_a_part_keeps_counts_from_call_to_call() {
    for (name, src) in [
        ("text", "pile: []\nfn step() { self.pile.push_back('x' * 1000000); }"),
        ("a list", "pile: []\nfn step() { const some = []; for (const i in 1000) some.push_back(i); for (const i in 20) self.pile.push_back(copy(some)); }"),
        ("a map", "pile: []\nfn step() { const some = map(); for (const i in 500) some.insert(i, i); for (const i in 10) self.pile.push_back(copy(some)); }"),
        ("objects", "fn step() { for (const i in 500) new { a: i, b: 'text' }; }"),
        ("fields", "n: 0\nfn step() { for (const i in 500) { self.n += 1; Obj.insert(self, `f${self.n}`, 1); } }"),
        ("captures", "pile: []\nfn step() { const big = 'x' * 1000000; self.pile.push_back((): int => big.len()); }"),
        ("source", "n: 0\nfn step() { for (const i in 100) { self.n += 1; parse(`o${self.n}: { fn f(a: int) -> int { a * 2 + 1 } }`, self); } }"),
    ] {
        let before = memory::mark();
        let mut graph = sealed(src, 8 * MB, SealOptions::default());
        let (calls, error) = until_it_fails(&mut graph, "part.step", 2000);
        assert!(error.contains("memory limit (8 MB)"), "{name}: {error}");
        assert!(calls > 1, "{name}: some calls are under the limit ({calls})");
        let held = memory::since(before) as usize;
        println!("{name}: {calls} calls, {:.1} MB held", held as f64 / MB as f64);
        assert!(held > 5 * MB && held < 12 * MB, "{name}: it stops near the limit ({:.1} MB held)", held as f64 / MB as f64);

        // the rest of the document goes on, however often the part is called again (one more may fit: what it holds is
        // measured again, and a map that just grew counted more while it did)
        for _ in 0..50 { let _ = call(&mut graph, "part.step"); }
        assert!(call(&mut graph, "part.step").is_err(), "{name}");
        assert!((memory::since(before) as usize) < 13 * MB, "{name}: it doesn't grow by being called again");
        graph.parse_stof_src("fn ok() -> int { 42 }", None, Profile::default()).unwrap();
        assert_eq!(call(&mut graph, "ok").unwrap(), Val::from(42i64), "{name}");
    }
}

#[test]
/// What a part makes and lets go, or gives back to its caller, isn't what it holds.
fn only_what_it_keeps_counts() {
    let mut graph = sealed("last: ''\nn: 0\nfn text() -> str { self.n += 1; 'x' * 1000000 }\nfn replace() { self.last = 'y' * 1000000; }", 4 * MB, SealOptions::default());
    for _ in 0..100 {
        call(&mut graph, "part.text").unwrap();
        call(&mut graph, "part.replace").unwrap();
    }
}

#[test]
/// One call that goes over is stopped, and the part's own try can't keep it going; the caller's catches it.
fn one_call_over_the_limit() {
    let mut graph = sealed("pile: []\nfn step() -> str { loop { try { self.pile.push_back('x' * 1000000); } catch { self.pile.push_back('caught'); } } }\nfn fine() -> int { 7 }", 4 * MB, SealOptions::default());
    graph.parse_stof_src("fn guarded() -> str { try { self.part.step(); } catch (e, message) { return message; } 'no error' }", None, Profile::default()).unwrap();
    let before = memory::mark();
    for _ in 0..20 {
        let message = call(&mut graph, "guarded").unwrap().to_string();
        assert!(message.contains("went over its memory limit (4 MB)"), "{message}");
    }
    assert!(memory::since(before) < 5 * MB as isize, "{}", memory::since(before));
}

#[test]
/// A part that's full runs again once something outside it drops what it holds.
fn dropping_what_it_holds_lets_it_run() {
    let mut graph = sealed("pile: []\nfn step() -> int { self.pile.push_back('x' * 1000000); self.pile.len() }", 4 * MB, SealOptions::default());
    graph.parse_stof_src("fn clear() { self.part.pile = []; }\nfn fill() { for (const i in 10) self.part.pile.push_back('x' * 1000000); }", None, Profile::default()).unwrap();
    until_it_fails(&mut graph, "part.step", 100);
    call(&mut graph, "clear").unwrap();
    assert_eq!(call(&mut graph, "part.step").unwrap(), Val::from(1i64));

    // and what's put in it from outside counts, once there's reason to measure it again
    call(&mut graph, "fill").unwrap();
    let (_, error) = until_it_fails(&mut graph, "part.step", 5);
    assert!(error.contains("holds more than its memory limit"), "{error}");
}

#[test]
/// What it may write to counts too, or it would keep things there; what a gate keeps is the gate's.
fn writes_count_and_gates_dont() {
    let mut graph = sealed("fn step() { root.shared.items.push_back('x' * 1000000); }", 4 * MB, SealOptions { writes: Some(vec!["root.shared".into()]), ..Default::default() });
    let (calls, error) = until_it_fails(&mut graph, "part.step", 100);
    assert!(calls <= 4 && error.contains("memory limit"), "{calls}: {error}");

    let mut graph = Graph::default();
    graph.parse_stof_src("store: { items: [] fn keep() { self.items.push_back('x' * 1000000); } }\npart: { keep: root.store.keep\n fn step() { self.keep(); } }", None, Profile::default()).unwrap();
    let part = graph.find_node_named("root.part", None).unwrap();
    let calls = graph.seal_calls(&["root.store.keep".into()]).unwrap();
    graph.seal_with(&part, &SealOptions { reads: Some(vec![]), memory: Some(MB / 2), calls: Some(calls), ..Default::default() }).unwrap();
    for _ in 0..20 { call(&mut graph, "part.step").unwrap(); }
}

#[test]
/// Processes a part starts are the part's: together they stay under its limit.
fn async_code_counts() {
    let mut graph = sealed("pile: []\nfn step() { const all = []; for (const i in 200) all.push_back(async { self.pile.push_back('x' * 1000000); 1 }); await all; }", 8 * MB, SealOptions::default());
    let before = memory::mark();
    let error = call(&mut graph, "part.step").unwrap_err();
    assert!(error.contains("memory limit"), "{error}");
    assert!(memory::since(before) < 12 * MB as isize, "{}", memory::since(before));
}

#[test]
/// Copies have a limit of their own, of the same size, and so does a copy of the document.
fn copies_have_their_own() {
    let mut graph = sealed("pile: []\nfn step() { self.pile.push_back('x' * 1000000); }", 4 * MB, SealOptions::default());
    graph.parse_stof_src("other: null\nfn make() { self.other = copy(self.part); }\nfn step_other() { self.other.step(); }", None, Profile::default()).unwrap();
    call(&mut graph, "make").unwrap();
    let mut twin = graph.duplicate().unwrap();
    let (first, _) = until_it_fails(&mut graph, "part.step", 100);
    let (other, error) = until_it_fails(&mut graph, "step_other", 100);
    let (twins, _) = until_it_fails(&mut twin, "part.step", 100);
    assert!(error.contains("memory limit"), "{error}");
    assert_eq!((first, first), (other, twins));
}

#[test]
/// The estimates behind the limit are close to what things really take (run with --nocapture to see them).
fn estimates_are_close() {
    for (name, src) in [
        ("empty objects", "fn step() { for (const i in 2000) new {}; }"),
        ("objects", "fn step() { for (const i in 2000) new { a: i, b: 'text', c: true }; }"),
        ("numbers", "pile: []\nfn step() { const some = []; for (const i in 1000) some.push_back(i); for (const i in 50) self.pile.push_back(copy(some)); }"),
        ("short text", "pile: null\nfn step() { self.pile = ('abc' * 50000).split('b'); }"),
        ("a set", "pile: []\nfn step() { const some = set(); for (const i in 500) some.insert(i); for (const i in 50) self.pile.push_back(copy(some)); }"),
        ("a map", "pile: []\nfn step() { const some = map(); for (const i in 500) some.insert(i, i); for (const i in 50) self.pile.push_back(copy(some)); }"),
        ("captures", "pile: []\nfn step() { for (const i in 1000) { const n = i; self.pile.push_back((): int => n); } }"),
    ] {
        let mut graph = sealed(src, 512 * MB, SealOptions::default());
        let before = memory::mark();
        call(&mut graph, "part.step").unwrap();
        let real = memory::since(before) as f64;

        // the smallest limit that lets it be called again, by halving
        let part = graph.find_node_named("root.part", None).unwrap();
        let (mut low, mut high) = (0usize, 64 * MB);
        while high - low > 10_000 {
            let limit = (low + high) / 2;
            graph.unseal(&part);
            graph.parse_stof_src("fn nothing() {}", Some(part.clone()), Profile::default()).unwrap();
            graph.seal_with(&part, &SealOptions { reads: Some(vec![]), memory: Some(limit), ..Default::default() }).unwrap();
            if call(&mut graph, "part.nothing").is_ok() { high = limit; } else { low = limit; }
        }
        println!("{name}: {:.2} of what it takes", high as f64 / real);
        assert!(high as f64 > real * 0.7 && (high as f64) < real * 1.4, "{name}: estimated {high}, took {real}");
    }
}
