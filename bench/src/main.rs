//! Runs a Stof benchmark file: parses it, then calls `main` N times, timing each part on its own.
//! Usage: stofbench <file.stof> [runs]
use std::time::Instant;
use stof::model::{Graph, Profile};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let runs: usize = args.get(2).and_then(|r| r.parse().ok()).unwrap_or(5);
    let src = std::fs::read_to_string(path).expect("read");

    let mut times = Vec::new();
    let mut parse_ms = 0.0;
    let mut result = String::new();
    for _ in 0..runs {
        // a fresh document each run, so state (Ex. fields a benchmark changes) starts the same
        let mut graph = Graph::default();
        graph.allow_system(); // benchmarks may import files (Ex. the Limitr engine)
        let t = Instant::now();
        graph.parse_stof_src(&src, None, Profile::default()).expect("parse");
        parse_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        let val = graph.call("main", None, vec![]).expect("main");
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        result = format!("{val:?}");
    }
    for t in &times { print!("{t:.3} "); }
    println!("| {result} | parse {parse_ms:.3}");
}
