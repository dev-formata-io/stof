# Stof benchmarks

The same small programs in Stof and in Lua 5.4, written the usual way in each language, to see how far Stof is from
a well-known embedded interpreter and where its time goes.

```bash
cd bench
cargo build --release      # the runner: parses a .stof file, then calls its #[main] function and times it
./bench.py 3               # each benchmark 3 times in both languages (needs lua5.4 on the PATH)
```

Only the work is timed, inside each process: not starting it, and not parsing (Stof's parse time is shown apart). The
runner builds Stof with the `basic` features and mimalloc, like the CLI. Each run starts from a freshly parsed document.

| benchmark | what it does |
|---|---|
| fib | `fib(25)`, recursive (242,785 calls) |
| loop | 1,000,000 iterations of integer arithmetic |
| fields | 1,000,000 reads and writes of an object's fields |
| methods | 1,000,000 method calls on an object |
| lists | push 1,000,000 numbers, then sum them with a for-in loop |
| maps | insert 200,000 string keys, then look each one up |
| sort | sort 200,000 numbers |
| strings | build 200,000 strings with interpolation, then join them |
| closures | `map` and `filter` with arrow functions over 50,000 numbers |
