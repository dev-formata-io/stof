# Changelog

## 0.14.10

A lasting memory limit for sealed parts, so a plugin that keeps a little more on every call can't fill the process's
memory, and a BSTF merge that keeps what both copies added, as merging Stof text does. Untrusted source can declare
lists in attributes, `{}` alone is a document, and parsing warns when a for loop hides one of your variables.

### New

- **A memory limit for a sealed part, from call to call.** `seal(plugin, reads = [], memory = 10MB)` (in JavaScript
  `doc.seal(path, { reads: [], memory: 10_000_000 })`, in Python `doc.seal(path, reads=[], memory=10_000_000)`) limits
  what the part keeps between calls, with what its code uses while it runs. A document's memory limit starts over with
  each call, so a plugin that kept a little more every time could fill the process's memory. A part that goes over
  fails with an error only code outside it can catch, and can't run again until something outside drops some of what it
  holds. What it keeps in objects from `writes` counts too. It's an estimate, within about a third of what's really
  used. `sealed(..)` lists it as `memory`.
- **A warning when a for loop hides a variable.** A loop has its own `iterable`, `length`, `index`, `first`, and
  `last`, so in `fn f(last: str) { for (const x in list) { pln(last); } }`, `last` is the loop's. That's unchanged,
  but parsing warns about it now.

### Changes

- **Merging BSTF gives what merging Stof text gives.** Parsing a BSTF copy of a document into another copy of it (both
  changed since) used to replace whole objects, so functions, fields, and objects that only the receiving copy had
  were lost. Now they stay, objects both have are merged, and what both have becomes the incoming one's, as it always
  has in the text formats. So a field deleted in the incoming copy isn't deleted by the merge: drop it (or the object)
  first to replace it whole.

### Fixes

- Untrusted source can have lists, sets, and maps of literals in attributes, and empty lists in fields
  (`cities: []` was refused as not a literal).
- `{}` alone is an empty document, and `root Name {}` an empty root (both failed to parse).
- `last` is true for the only item of a one-item list in a for loop.

## 0.14.9

Keyrings: many keys for HTTP requests as one secret, opened by any one of several post-quantum unlock keys. The new
`Keyring` library seals keys with their hosts into one line of text and gives a document those keys as `Http::secret`
keys, and every host can do the same (`Graph::http_keyring`, `StofDoc.keyring`, `Doc.keyring`). `Age::generate` makes
post-quantum identities now (classic ones still work), and Stof's dependencies are up to date where it was safe.

### New

- **Keyrings: many keys for HTTP requests as one secret.** A keyring is keys for `Http::secret`, each with the hosts
  it may go to, sealed into one line of text (`stof-keyring-1:...`) that any one of several unlock keys opens. Keep
  the keyring and the unlock keys apart (Ex. the keyring in a server's environment, an unlock key in a policy a
  service sends it): neither gives a key alone, and removing an unlock key stops the keyring opening with it. Sealing
  needs only the unlock keys' public halves, so the keys never pass through whoever keeps the unlock keys. The
  `Keyring` library makes unlock keys (`Keyring::generate`, `Keyring::public`), seals keyrings (`Keyring::seal`), and
  opens them (`Keyring::open`, which gives the document the keys and returns their names; code uses them with
  `Keyring::secret(name)`, the same as `Http::secret(name)`, and never sees them). Hosts open them as their own keys
  with `Graph::http_keyring`, `StofDoc.keyring`, and `Doc.keyring`, and seal them with
  `stof::model::keyring::seal_keyring`, `StofDoc.sealKeyring`, and `Doc.seal_keyring`. Unlock keys are age
  post-quantum keys (hybrid ML-KEM-768 and X25519); a keyring is about 2KB bigger for each unlock key it's sealed to.
  The "age_encrypt" feature has it (the JavaScript SDK and the Python package do).

### Changes

- **`Age::generate` makes post-quantum identities:** hybrid ML-KEM-768 and X25519 (`AGE-SECRET-KEY-PQ-1...`, with an
  `age1pq1...` public key of about 2KB), with age 0.13. Classic X25519 identities and public keys
  (`AGE-SECRET-KEY-1...`, `age1...`) still work everywhere they did, and a `Data<Age>` saved before loads as it was,
  so data encrypted before still opens. One blob can't be encrypted to both kinds at once (age refuses: it would be
  only as safe as its classic keys), and `Age::blobify` says so.
- **Dependencies:** age 0.13, base64 0.23, sha2 0.11, ed25519-dalek 3, quick-xml 0.42, compact_str 0.10, lopdf 0.48,
  toml 1, walkdir 3, zip 9, getrandom 0.4 (one version for the crate and age), and the latest compatible versions of
  the rest. Signatures, digests, and BSTF are unchanged.

## 0.14.8

A patch for `Time.start_of_period` on the last days of the month: `monthly:last` and `monthly:29` to `monthly:31`
now fall back to the right day in shorter months (Limitr's monthly resets on those days).

### Fixes

- **`Time.start_of_period` with `monthly:last` and `monthly:29/30/31` falls back to the right day:** before the day
  came round in the current month, the previous month's start kept the day clamped to the current month (Ex.
  `monthly:last` on 10 Feb 2027 gave 28 Jan, and all of April gave 30 Mar). The requested day (31 for `last`) is now
  clamped to each month's own length. Weekly, nth weekday, yearly, quarterly, and `monthly:1` to `monthly:28` are
  unchanged.

## 0.14.7

A patch for 0.14.6's sealed copies: the objects a sealed type gives each new instance belong to the instance again, so
what's put in them can be removed (Limitr's customers, under its sealed engine types). Copies with code are still
sealed.

### Fixes

- **What a sealed type gives each new instance is the instance's own again:** 0.14.6 sealed every copy of a sealed
  part, including the empty objects a sealed type's fields start with (Ex. `obj! items: {}`), so nothing put in them
  could be removed again (Limitr's customers, under a policy cast to its sealed engine type). A copy with no functions
  is data with no code to confine, so it isn't sealed; a copy with functions in it still is.

## 0.14.6

Stof runs about 1.5x to 2.2x faster than 0.14.5 with no change in what code does (calls, field paths, and casts keep
what they found; Limitr's `allow` is about 1.3x faster and `check` 1.45x), and the AI package's streams about 2x faster
per chunk. `Std::from_json` and `Std::to_json` turn JSON into plain values and back without the document. Seals are
tighter: untrusted source is held (confined to nothing, unseen by scans) until it's sealed, copies of sealed parts are
sealed, sealed functions can't be attached elsewhere, untrusted source can't declare `#[main]`, and what a model wrote
for an intent is sealed again after a load. A seal can grant objects to change (`writes`), and intents can too
(`#[writes]`), or skip the sandbox (`#[trusted]`); an intent's model is told where it runs. The `nanoid` dependency is
gone: ids and random values come from the OS through `getrandom`.

### New

- **`Std::from_json(source)`:** JSON text (or a blob) as a plain value, without putting anything in the document:
  objects become maps, arrays lists, and numbers, strings, booleans, and null their own values, the same values as
  parsing into an object and reading its fields back. About 20x faster than that for a small object. The AI package
  uses it for every streamed event (`<Ai>.parse_json`, and OpenAI Chat Completions chunks), so a forwarded stream does
  about 30% less work per chunk.
- **`Std::to_json(value)`:** a value as compact JSON text, the counterpart of `from_json`: maps and objects become JSON
  objects (an object's fields, keys in order, functions left out), lists and sets arrays, and whole floats integers
  (JSON has one kind of number). The AI package's `<Ai>.json` is now this call (same text as before), about 17x faster
  for a small event, so an encoded stream chunk (the router with budget caps) does about a third less work.
- **`seal(.., writes = [objects])`:** a confined part may change these objects too (and everything under them), not
  only itself. They're kept as paths and looked up each time the part is entered, like `reads`, and `sealed()` lists
  them. Writes alone confine the part to itself and them, and sealing again never widens them.
- **Intents that change the document, and trusted intents (AI package):** `#[writes(obj or list)]` gives an intent's
  code objects it may read and change, as `self.<name>` (Ex. `#[writes(root)] intent fn clean() { 'combine first and
  last into a name field' }`). `#[trusted]` skips the sandbox: the code is parsed as the document's own and runs with
  everything the document has, still checked by its examples and checks before it's kept.
- **An intent's model is told where it is:** its task now says the path of the object the intent is declared on, that
  `self` is the code's own object and not that one, the document path of each object it's given (and whether it may
  read, change, or call it), and that any other path, `root` included, finds nothing. Models wrote `root.x = ..` from
  inside the sandbox before, which finds nothing there.

### Changed

- **Faster (no change in what code does):** compared with 0.14.5 on bench/ (median of 5 runs, wall time): fib 2.2x
  faster, lists 2.2x, methods 1.9x, strings 1.75x, loop 1.6x, maps 1.6x, sort 1.5x, fields 1.5x, and closures 1.3x.
  A Limitr `allow` is about 1.3x faster, and a `check` about 1.45x. The main changes:
  - **Calls, field paths, and object casts keep what they found.** A call keeps its function or library function,
    including library calls (Ex. `Time::now()`), calls through a type (Ex. `<Ai>.plain()`), optional paths
    (Ex. `text?.trim()`), and async calls or ones with parameter defaults. A field path in a function's body keeps its
    field (Ex. `self.count`, `user.name = x`). A parameter or return typed with an object type keeps the last object
    that was already of that type. Each is used again only while nothing it read has changed. Every object has a
    change stamp, and anything that could change what a name finds clears them all: roots, types, seals, a value
    becoming or stopping being an object or function, and objects added, removed, moved, or renamed. Nothing kept is
    stored or travels with a document, so merging, splitting, importing, and parsing documents work as before
    (`lang/kept.stof`).
  - **Calls cost less.** A Stof function runs its shared, flattened body directly, binds plain parameters straight into
    its scope, and ends with one instruction instead of five. A library call reuses the instructions it made last time
    from the same place: Stof's own library functions make the same ones for the same call, and a host's own are still
    made each time. Value library calls (Ex. `list.len()`, `map.get(k)`) run in place without a scope of their own. A
    cast to the type a value already has is skipped.
  - **Less work per instruction.**
    - Statement locations and jump tags skip the full instruction step.
    - Two numbers in `+`, `-`, `*`, `<`, `>` take a direct path, with the same results (overflow, units, int and
      float).
    - Common runs in a function's body run as one instruction: `i < 10`, `let x = 0`, `i += 1`, and a loop going back
      to its top.
    - A `for (x in ..)` loop over a list, map, set, tuple, or string steps natively.
    - A process counts fewer steps for the same code, so it yields to other processes a little less often.
  - **Local variables are found faster.** Each scope keeps a 64-bit set of the names it has, so a lookup skips scopes
    without the name, and a plain-name load or assignment goes to the local first.
  - **Objects are cheaper to make and drop.**
    - New ids are made in place from a per-thread buffer of random bytes: the same 14 URL-safe characters, and a
      forked process draws its own. `Std::nanoid`, `Std::random`, and the names Stof makes while parsing draw from it
      too (same alphabet and lengths). Seal keys still come straight from the OS.
    - `new` looks for constructors only when the object has a prototype.
    - Dropping an object that isn't a type no longer searches every type.
    - Making an object of a type lists the fields without building maps.
- **Router streams about 2x faster per chunk (AI package, same events and text):** a forwarded Anthropic stream that
  is re-encoded (the router with budget caps) went from about 380 to 180 us per chunk, a passed-through one from about
  260 to 150 us, and a plain stream from about 115 to 90 us (vs 0.14.5, sandbox build). `forward_next` looks up the
  adapter only when it encodes, `parse_json` trims the text once, `absorb` sets a text run's kind and phase only when they
  change, and the Anthropic adapter returns a text delta before looking up its block.
- **AI package: a call's events are read without spawning processes:** `next`, `read`, `pull`, and `absorb` are plain
  functions now (were `async`), so each streamed event no longer starts and awaits four processes. With the faster
  calls above, a forwarded stream went from about 138 to 108 us per chunk, a passed-through one about 20% faster, and a
  plain stream about 14%. `await ai.next(call)` works as before (awaiting a value gives the value); code that started
  `next` without awaiting it to run it alongside other work now runs it right away. An error thrown while a call is
  read carries fewer "awaited process failed:" prefixes, and a long stream yields to other processes less often.
- **Rust API:**
  - `Instruction` has a new provided method, `kind()` (keep the default for your own instructions), and `InsKind` has
    new variants (`FuncCall`, `CallEnd`, `Value`, `Empty`, `LoopBack`).
  - `ValRef<Val>::write()` returns a guard that records a change of an object or function value. It derefs like the
    `RwLock` guard, and `ValWrite` and `ItemWrite` hold it too.
  - `CallEnd` and `TypeCast` are new instructions. `Func` has a skipped `param_decls` field. `SymbolTable::declare_new`
    and `Variable::is_type_of` are new. `Scope` has a skipped name-bit field (a deserialized scope starts with every
    bit).
  - `Graph::insert_type` gives the object a `#[type]` attribute when it has none, as parsing and `Obj.create_type` do,
    so dropping an object without one doesn't search the typemap.
  - What the caches keep (`Node` stamps, `Graph` instances, and the kept-lookup types) is crate-private.
  - `nanoid` is no longer a dependency: random bytes come straight from the OS through `getrandom` (already used by
    the wasm build).
  - `Seals` has a new `held` field (functions from untrusted source not sealed yet), and `Graph` has `guarding()` and
    `confining()`, the checks that replace `seals.nodes.is_empty()` and `seals.confines.is_empty()`.

### Fixed

- **`drop(a, b)` runs each object's own `#[dropped]` functions:** when several objects were dropped at once, the
  `#[dropped]` functions of each one were called on the last one (an error when it didn't have them, or the wrong
  object changed when it did).
- **Untrusted source is held until it's sealed:** between `parse(src, obj, 'stof', 'untrusted')` and `seal(obj, ..)`,
  its functions were plain ones, so code that ran in between (Ex. another process sending an event with
  `funcs(attributes = ..)`) could find them and run them with the document's access. Now, until a seal covers them,
  they run confined to nothing (their own object, no libraries, no network, no gates) and document scans skip them;
  the seal then decides what they reach. Untrusted source can't declare `#[main]` functions either (a host runs them
  by scanning the document).
- **A copy of a sealed part is sealed:** `copy(part)` (or a copy of an object inside one, or holding one) made a plain
  object, so its code ran unconfined and document scans found it. The copy is now sealed and confined the same way,
  as a removable part of its own. That covers the objects a sealed type gives each new instance too.
- **What a model wrote for an intent is sandboxed after a load (AI package):** seals are never stored in a document,
  so an intent's code in a saved document (Ex. built in CI with `build_intents`, then shipped) ran unsealed once it was
  loaded. It's sealed again, with its intent's grants, before it runs or is checked.
- **A sealed function can't be attached to another object:** `Data::attach` put it there, where that object's own
  scans (Ex. `other.funcs()`) listed code from somewhere else. It's refused, like moving it.
- **`instance_of` on a prototype chain that loops:** an object whose prototypes come back around (Ex. `a`'s prototype
  is `b`, and `b`'s is `a`) made `Obj::instance_of` overflow the stack. It now ends the chain and returns false when
  the type isn't on it.

## 0.14.5

Hosts can see and act on what a document throws: a failed call carries the thrown value, as `StofError` in Python
and JavaScript (in JavaScript, calls now reject with it instead of a string). A Python library function can call back
into the document that called it when it's async, as a JavaScript one can. `ai.forward` takes request options
(`retries`, `fallback`) that a provider's format can't say, `Time::start_of_period` takes a bare `'monthly'`,
`'weekly'`, `'quarterly'`, or `'yearly'`, and a big document no longer times out while it's parsed (Ex. in the
language server).

### New

- **`ai.forward` takes `options`:** fields for the request a provider-format body becomes, over the body's own, for
  what the format can't say: `retries` (Ex. 0 when the caller's SDK already retries, so a rate limit isn't retried
  twice over) and `fallback` models to try when the model fails. `forward(format, body, handlers, provider, meta,
  options)`; without them, nothing changes.
- **A failed call carries what was thrown:** when a call fails because the document threw (Ex.
  `throw({'kind': 'denied', 'message': 'out of budget'})`), the host gets that value, not only its text. In Python,
  `Doc.call` and `Doc.call_source` raise `pystof.StofError`, a `ValueError` with the same message as before and
  `.value`, the thrown value (None for other failures). In JavaScript, see Changed.
- **A reset schedule named alone:** `Time::start_of_period` takes `'monthly'`, `'weekly'`, `'quarterly'` and
  `'yearly'` on their own, starting at the beginning (`'monthly:1'`, `'weekly:mon'`, `'quarterly:1'`, `'yearly:1-1'`);
  before, they gave null.
- **Python library functions can call back into their document:** one added with `is_async=True` (awaited in Stof,
  `await App.lookup(..)`) runs while its call waits for it, with the document let go, so it can get, set, and call
  the document that called it, as a JavaScript async function can; other threads' calls run meanwhile. A function
  that isn't async still runs with the document held (a call back in raises, as before).

### Changed

- **JavaScript calls throw a `StofError`, not a string:** `call`, `procCall`, `sync_call`, `callSource` and
  `sync_call_source` reject with a `StofError` (an `Error`, exported from `@formata/stof`) whose `message` is the text
  they threw before, and `String(error)` gives that text alone, as it did. Its `value` is what the document threw
  (maps are Maps: `toPlain(error.value)`), or undefined. Code that read the error with `String(error)` or
  `error.message` works as before; code that treated it as a string (`typeof error === 'string'`, `error.includes(..)`)
  needs `String(error)`.

### Fixed

- **A big document no longer times out while it's parsed:** each value a parse evaluates now gets the host's time
  limit (and memory limit) to itself, as a call does. Before, the whole parse shared one deadline, so a large package
  (Ex. Limitr's, in the language server's 2-second sandbox) failed partway with "execution timed out", reported on
  whatever line it had reached.

## 0.14.4

Calls that wait don't poll anymore. In JavaScript and Python, a call waiting on the network, a timer, or a host
promise sleeps until the engine says what it waits on happened, and goes on at once: 100 concurrent model streams on
one document in JavaScript went from 111 s to 13-16 s, the event loop still gets a turn at least every 10 ms, and
Windows no longer waits for its timer tick at each wake. The AI package does about a quarter less work per streamed
event, and a hook's refusal can be a rate limit (a 429 that SDKs retry on their own). A field and a function can no
longer share a name in one object, and an inline `using` passed to an async call is dropped when the call ends.

### New

- **A hook's refusal can be a rate limit:** a before hook that refuses with `{message, retry_after, kind: 'rate_limit'}`
  makes `ai.forward` answer with the provider's rate limit error (a 429 with `retry-after`), which SDKs retry on their
  own after that wait. Other refusals are still the provider's permission error (a 403), which SDKs leave to the app
  (Ex. a budget that resets next month). The error is `denied` either way, with the map as its `reason`.

- **A call that only waits sleeps until it wakes, in JavaScript and Python:** waiting on the network, a timer, or a
  host promise, a call used to check back on a timer (at least 1 ms each time in Node, about 4 ms in a browser, 1 ms
  in Python), so each wait cost dead time and many waiting calls kept the engine idle. Now the engine tells the host
  when what a call waits on is set (a response arrived, a promise settled) and when its next wake time is (a sleep,
  its time limit), and the call sleeps until then: nothing polls, and it goes on as soon as it can. A stop
  (`doc.exit`) wakes it too. Calls that wait a lot at once get much faster (in JavaScript, 100 concurrent model
  streams on one document went from 111 s to 13-16 s; in Python, 100 threads of fetches from 0.71 s to 0.46 s), and a
  `sleep` is as long as it says.
- **JavaScript: the engine goes straight to the next call, and the event loop still gets its turns:** a handoff
  waited a timer tick (at least 1 ms, and on Windows the system's ~15.6 ms tick), which added up under contention. Now
  the next call takes the engine at once, and if the event loop hasn't had a turn for 10 ms, it gets one first, so
  I/O and timers are never held off for long. A busy call still yields every 20 ms (with `setImmediate` in Node and
  Bun, a timer elsewhere), but not right after it slept. With Windows' timer resolution, 100 calls of five 20 ms
  waits went from 18 s on 0.14.3 to under 0.2 s.
- **Python: a call runs without the GIL from start to end,** taking the document back after a wait without
  returning to Python in between.
- **The AI package does less for each event of a stream:** `plain` copies plain values as they are instead of a call
  for each, and an event isn't given to event hooks a call doesn't have (about a quarter less time per event).

### Fixes

- **A field and a function can't share a name in one object:** the later one silently took the name (a field beside a
  function of the same name left `fields()`, and `self.name` found the function). Either order is now a parse error.
  A function replacing a function, or a field a field, is still fine.
- **Removing or replacing a function with an expression body takes its separator too:** `fn b() -> int 2,` left
  its `,` behind (and the text no longer parsed), and an inline one left no space before the `}` after it.
- **A call that wakes past its time limit fails:** a process that slept past its limit (Ex. its host's timer fired
  late on a busy machine) went on and could finish. It now fails as it wakes, the same as one checked while asleep.
- **Reading the body of a request that failed says why:** `Http.text`, `Http.blob`, `Http.size`, and `Http.parse` on
  a response with no body (a failed request's map has only its `error`, Ex. the connection was refused) failed with
  "must have a 'bytes' key-value blob body". The error now carries the request's own error.
- **`f(using new { .. })` to an async function drops the object:** an async call evaluates its arguments in its own
  process, where the object was owned by a scope that never ended. The arguments now have a scope of their own there,
  dropped when the call ends.

## 0.14.3

Calls on one document share it well. A Python call lets go of its document while it waits on the network or a timer,
so one slow model call no longer holds up every other thread, and a JavaScript call is whole between its waits, so
concurrent calls can't cut into each other. Forwarding is finished for routers: a model with a '/' goes to the provider
it's given, a stream's last frames finish its call, a hook can refuse with a `retry_after`, and usage carries a
provider's reported cost and OpenAI's 12-hour cache writes. Template strings nest, and a sealed document's imported
children can be read by name.

### New

- **`doc.iterate` takes a time limit for each step:** `{ timeout }` in JavaScript (ms) and `timeout=` in Python
  (seconds), like `procCall` and `call`, so reading a model that pauses to think isn't cut off by the document's limit.
- **A hook can refuse with a map:** a before hook that returns `{message, retry_after}` refuses the call with that
  message, and `retry_after` (seconds) is on the `denied` error, so `ai.forward` answers with a `retry-after` header.
- **A provider's reported cost is in the usage:** `openai_chat` keeps a call's `cost` (USD) when the provider sends
  one (Ex. OpenRouter), so an app can price calls to models it doesn't list.
- **OpenAI's 12-hour cache writes are counted apart:** `openai` adds `cache_write_12h` to the usage (from
  `cache_write_tokens_details.ttl_12h_tokens`), the part of `cache_write` kept for 12 hours, which costs twice a
  30-minute write.
- **Count rules can mark a vocabulary as a stand-in:** `exact: false` counts with the vocabulary and reports an
  estimate. The `openai` adapter counts exactly with `o200k_base` only for the models it's published for (GPT-4o
  through GPT-5, the o-series, GPT OSS), and estimates with it for the rest (Ex. GPT-6).

### Fixes

- **A Python call lets go of its document while it waits.** A call waiting on the network or a timer (Ex. a model's
  stream, `sleep`) held the document, so every other thread's call on it waited too (one slow model call held up a
  whole server). Now other calls run meanwhile, and the waiting call sees what they changed when it goes on. Between
  waits a call still has the document to itself.
- **A JavaScript call is whole between its waits.** Calls on one document took turns at every step, so two at once
  could cut into each other (Ex. in the middle of `self.count += 1`, losing counts). Now a call holds its document
  except while it waits (on the network, a timer, or a host promise), as in Python. Calls on other documents still
  take turns step by step.
- **`ai.forward` sends a model with a '/' in its name to the provider it's given** (Ex. Groq's
  'openai/gpt-oss-120b' went to a provider named 'openai').
- **A forwarded stream's last frames finish the call.** The events that came with the frames `ai.forward_next` gives
  are taken before it gives them, so a client that stops at the last frame it knows (OpenAI's Python SDK stops at
  `[DONE]`) has a call that's done, with its after hooks run, not one it cancels.
- **A sealed object's imported children can be read by name.** After a bstf round trip an imported child has no field
  until a lookup makes one, and the seal refused that (`can't add`); a field for a child that's already there adds
  nothing, so it's allowed now. A field that's new is still refused.
- **Template strings can hold template strings:** an expression in `` `${..}` `` can have its own strings, braces, and
  templates (`` `a ${`b ${c}`}` ``).

## 0.14.2

Token counting, forwarding, and more providers. `Bpe` counts tokens natively and `ai.count` counts a request locally;
`ai.forward` takes a provider's own requests and answers in its format, streamed too (one host call at a time, with
`doc.iterate`); Gemini, Bedrock, Vertex AI, and Azure OpenAI work out of the box, with signed requests; and the
built-in AI package is about a tenth the size.

### New

- **Copy a document in Python: `doc.clone()`** (and `copy.copy(doc)`, `copy.deepcopy(doc)`), like `clone()` in
  JavaScript: a copy that's its own (a change to one never shows in the other), sealed the same, with the same limits,
  network access, keys, library functions, and AI providers.
- **`Bpe`: count tokens with a vocabulary, natively.** `Bpe::from_blob(vocab)` loads a tiktoken file as `Data<Bpe>`, and
  `count`, `encode`, and `decode` match OpenAI's tiktoken exactly (checked on `o200k_base`, `cl100k_base`, and
  `r50k_base`). `Bpe::estimate(text)` estimates with no vocabulary at all, within a few percent of `o200k_base` on code
  and prose. Stof ships no vocabularies (load the one you need, Ex. from the Limitr repo). The `bpe` feature is in the
  CLI, JavaScript, and Python builds (`full` and `js`); Rust users opt in.
- **`ai.count` counts locally: no network, no key.** Text counts exactly with a loaded vocabulary
  (`ai.vocabulary(name, blob)`) and is estimated otherwise. Images count by their model's rule, from the size in their
  header (PNG, JPEG, GIF, WebP) or the part's `width` and `height`; an image with only a URL counts as the most it can
  be. `ai.count_rules(models, rules)` sets a model's vocabulary, image rule, and framing over its adapter's, and
  `ai.count(request, detail = true)` gives the parts and whether the count is exact. `anthropic` counts locally now
  too; the provider's `count: 'api'` uses the counting endpoint as before.
- **`ai.forward`: a provider's own requests in, its own answers out.** `ai.forward(format, body, ...)` takes a request
  as the Anthropic Messages, OpenAI Responses, or Chat Completions API gets it (Ex. from that provider's SDK), runs it
  with the hooks like any call, and answers in that format: the JSON, the streamed events (`ai.forward_next(call)`),
  or the error the SDK expects (a hook's refusal is a 403, which SDKs don't retry). Each adapter has `decode`,
  `encode`, `encode_event`, and `encode_error`, and keeps what it doesn't map (fields, blocks, server tools) as it is.
  When the provider speaks the request's format and the hooks changed nothing but the model, the request and the
  answer pass through as they are.
- **More providers, out of the box.** `gemini` (Google's Gemini API, on AI Studio or Vertex AI, with thought
  signatures, and `forward` from Google's Gen AI SDK), `bedrock` (Amazon Bedrock's Converse API, signed, streamed),
  `vertex` (Claude on Vertex AI), and `azure` (Azure OpenAI). `gemini` and `bedrock` set themselves up like
  `anthropic` and `openai`. `ai.forward_count` answers a provider's token counting request locally, and `forward`'s
  results carry the answer's `headers` (`content-type`, and `retry-after` for an error that has one).
- **Signed requests: `Http::fetch` and `Http::stream` take `sign`.** `{'aws': Http::secret('aws'), 'region': ..,
  'service': ..}` signs a request with AWS Signature Version 4, with the host's key, which the document never reads.
  `Http::next(resp, 'aws')` reads AWS event streams (Ex. Bedrock's). Native and JavaScript hosts share the code.
- **Streams outlive a call that returns.** A host call that returns leaves the streams it opened (`Http::stream`, and a
  host's AI provider calls in JavaScript) open for later calls to read, until they're read to the end or closed: Ex.
  `ai.forward`, then `ai.forward_next` with `doc.iterate`, as a router writes the answer to its response. A call that
  fails or is stopped still closes its own. Before, every stream closed with the call that opened it.
- **`Std::sha256(data, key)`: HMAC-SHA256 with a key** (Ex. to check a webhook's signature).
- **`doc.iterate(path, args, close)` in JavaScript and Python.** Calls a function until it returns null, giving each
  value as it comes: an async iterator in JavaScript, an iterator (and context manager) in Python. Stopping early calls
  `close` with the same arguments (Ex. `doc.iterate('ai.forward_next', [call], close='ai.forward_close')`).
- **`bstz`: bstf, compressed.** `blobify('bstz', obj)` is a bstf in a deflate zip, about a tenth the size for a
  package. Importing reads either one under either name. The built-in AI package is bstz now: 118 KB, about a tenth
  its bstf size (157 KB as base64 in the JavaScript SDK). The `ai` feature needs `pkg` (its zip support).

### Fixes

- **`(expr)[index]` indexes.** An index after a parenthesized expression (Ex. `(await Http::next(resp, 'sse'))['data']`)
  was dropped, silently giving the whole value. It chains like a name now: `[index]`, `.field`, `.method()`, and
  `?.field`, any number of times.
- **The time limit stops busy loops running side by side.** With two or more processes running (Ex. tests, or async
  blocks), each turn was shorter than the interval between clock reads, and the count started over every turn, so a
  busy loop in one of them never hit the time limit and ran forever. The count is kept on the process now.
- **A written intent runs about 5 times faster.** Each call worked out the intent's whole spec and described every
  attribute (examples included) just to find what was written, which was most of the call: about 0.5 ms in
  JavaScript, against about 14 µs for a plain function. Now a call checks that the intent's text and attributes are the
  same as when it was written, and runs the code. Changing either still has it written again.
- **`#[each]` intents can return `obj`.** The model's JSON answer was a map, so `-> obj` failed with `cannot cast map
  to obj`. Now a JSON object answer becomes an object (and anything else is an `intent` error saying so).
- **A thrown error map reads as its message.** An uncaught error from the AI package reached the host as
  `error thrown: {kind: "intent", message: "..", retry: false, status: null}`; now it's
  `intent: the intent pirate wasn't written: ...`. A thrown map with a `message` reads as that message, after its
  `kind` when it has one. A `catch` block still gets the map.

## 0.14.1

A patch for memory and copies. Documents you stop using are freed in JavaScript and Python, even when their
library functions refer back to them; `clone()` copies the whole document, sealed; `dispose()` is safe to call twice
and `using` works; and `stof test` reports each test once.

### Fixes

- **Documents you stop using are freed, in JavaScript and Python.** A library function that refers back to its
  document (Ex. one that calls back into `doc`, and the ones `allowHttp()` and `ai()` add) kept the document,
  and all its memory, for as long as the process ran: in JavaScript, about 12,000 such documents filled WebAssembly's
  4 GB and crashed the engine; in Python, the cycle was never collected. Now the engine holds a document's functions
  only weakly (JavaScript) and Python's garbage collector can see them (`Doc` takes part in it), so a dropped document
  is collected like any other value. In JavaScript, a freed document's functions also leave the engine's table of
  functions (they stayed there even after `dispose()`).
- **`dispose()` is safe and clear.** Disposing twice does nothing, and using a disposed document throws `this Stof
  document was disposed: create a new document` (`doc.disposed` says so) instead of an engine error. It also closes
  the document's open streams and AI provider calls. `StofDoc` has `[Symbol.dispose]`, so `using doc = await
  StofDoc.new(..)` disposes it at the end of its scope.
- **`clone()` copies the whole document, sealed.** In JavaScript, a clone used to get only the objects: it arrived
  unsealed (seals live with the host, not in the document), with the default limits and settings, and with none of the
  document's library functions, network access, keys, or AI providers, so calling `App::x` on it failed. Now it gets
  all of them, and its objects and data are its own. In Rust, `Graph::duplicate()` makes the same copy (a plain
  `clone()` shares field values between the two graphs).
- **`stof test` reports each test once.** A process a test starts (Ex. an async block that throws, for the test to
  catch) isn't the test, but the runner printed `test ... failed` for the test each time one ended in an error, even
  though the test then passed (and the summary said so). And an `#[errors]` test that awaited one that threw failed: the
  runner took that error as the test's own. Now only the test's own process decides, and is reported.
- **A full engine says why.** When WebAssembly's memory is nearly full, the error for a crashed call or a document
  that couldn't be created says so and points to `dispose()`, instead of only `unreachable`.

- **An intent whose model call fails says why.** When the model's call fails (Ex. a bad or missing key), the intent's
  error now ends with the provider's reason: `the intent greet wasn't written: the model stopped (error): bad key,
  before define passed` (and `wasn't done: ...` for `#[each]`), not only `the model stopped (error)`.

## 0.14.0

AI in Stof: `@formata/ai`, built in, calls OpenAI, Anthropic, and compatible models, runs `#[tool]` functions and
MCP servers' tools in agents, and puts hooks around every model and tool call, so a pricing or policy layer (Ex.
Limitr) can meter, route, and allow them. And intents: functions declared by what they should do
(`intent fn price(seats: int) -> int { 'the monthly price for this many seats' }`), which an executor makes work. The
AI package has a model write them in Stof the first time they're called, in a sandbox, checked by your examples and
checks, and runs them with no model after. Under it: streaming HTTP, keys a document can use but never see, and calls
a host can stop. Also: functions without bodies, built-in packages, quiet caught errors, `++`/`--`/`??=`, and
destructuring assignment.

### Intents (the language)

- **`intent fn name(..) -> T { what it should do }`:** a function declared by what it should do. Its body is
  worked out on each call, like any body (with `self` and its parameters: a string, a `"""` string, or any
  expression), and the function gives it to the document's intent executor with the function and its arguments. It
  has an `#[intent]` attribute and the body `await intent(this, text, [args])` (`intent` is a keyword only before
  `fn`; it's still a name anywhere else). An intent needs a body. `async intent fn` (or `intent async fn`) is async
  like any `async fn`: a call gives a promise.
- **`Std::intent(func, text, args)`:** runs an intent with its executor: the intent's `#[ai(obj)]`, or else the one
  object declared with `#[intents]` (more than one is an error; a confined sealed part can't declare itself the
  executor). An executor is any object with `fn intent(func: fn, text: str, args: list)`, its own or its type's,
  async or not. With no executor, an intent gives null, and Stof warns once. Stof keeps where the executor is, and
  looks again when it's gone or another `#[intents]` field is parsed (`Graph::intent_executor`).
- **`Std::intent_executor(func)`:** the executor an intent runs with, or null.
- **`Std::lib_funcs(lib)`:** a library's functions as signatures (Ex. `Str::split(val: str, sep: str = ..)`), from the
  functions themselves, so they're there in every build (docs aren't). Test: `lib_funcs`.
- **Functions without bodies:** `fn noop();` declares a function without a body. It gives null (any return type that
  takes null), until something gives it a body. A function without a body and without the `;` is still an error.
- **Tests:** `lang/funcs/intents.stof` (executors that are plain objects, types, and async; async intents; text
  worked out on each call; an intent's own executor; intents that return nothing; functions without bodies; `intent` as a name) and
  `intents_and_functions_without_bodies` (no executor, two executors, an executor that's gone, an intent without a
  body).

### Known providers set themselves up (`@formata/ai`)

A model naming `anthropic` or `openai` (Ex. `'anthropic/claude-sonnet-5-5'`), when the Ai has no provider by that
name, configures it the first time: its adapter (`anthropic`, or `openai` for the Responses API) and the key of the
same name. So a key is all they need. A provider configured with `provider(name, ..)` is used as it is.
`<Ai>.known_providers()` lists them. Test: `known_providers_set_themselves_up`.

### Intents (`@formata/ai`)

An `Ai` is an intent executor (`#[intents] Ai writer: { intent_model: '..' }`; the README's Intents section and
`official/ai/docs/intents.md`):

```stof
#[intents]
Ai writer: { intent_model: 'anthropic/claude-sonnet-5-5' }

#[examples([([10], 100), ([50], 400)])]
intent fn price(seats: int) -> int {
    'The monthly price for this many seats: $10 each, 20% off at 50 or more.'
}
```

- **Written once (the default):** the first call has the Ai's model write the function in Stof, with a `define` tool
  (and `attempt` to try it). What it defines is parsed as untrusted source, must have the declared signature, and is
  sealed and confined. Then its `#[examples([([args], result), ..])]` and `#[checks]` (functions given the written
  function, which throw when it's wrong) must pass, or the model sees why and defines it again. Every call after runs
  the written code with no model.
- **The sandbox:** the code reads only the intent's `#[reads]` (objects, read only, as `self.<name>`) and calls only
  its `#[calls]`: functions (`self.<name>(..)`) or objects, which grant every function in them (their own, their
  type's, and their children's, but not an Ai's or a sealed part's inside them) and reading everything in them
  (`self.billing.charge(..)`, `self.billing.rules.discount(..)`; with `#[each]`, a child's function is a tool named by
  its path, Ex. `rules_discount`). It uses the pure libraries (Std, Str, Num, List, Map,
  Set, Tup, Time, Ver, Obj: no network, files, or environment) plus its `#[libs]` (`'all'` for any library the document
  has, for development), reaches only its `#[hosts]` (none by default), and runs at most `#[time]` per call (1s).
- **What the model sees:** a short guide to writing Stof well (the language, its rules that trip people up, and the
  pure libraries' functions; no docs, which production builds don't have), the task (signature, text, examples,
  checks, what it may read and call, and the signatures of its libraries beyond the pure ones, from
  `Std::lib_funcs`), and its tools. The README's Intents section has it all.
- **Kept until the intent changes:** the written code stays in the document (an `Intent` under the Ai's `intents`),
  and is written again when the intent's text, signature, or attributes change; the old code is dropped once the new
  one passes. A call finds the code by the intent's text and attributes as it last ran (no hashing per call). An
  intent whose text changes is written again for the new text (so text that differs on every call is written on every
  call: that's what `#[each]` is for).
- **Other attributes:** `#[model]`, `#[tools]` and `#[handlers]` (tools and hooks for its model's calls, Ex. a meter;
  each request's `meta.intent` names the intent), `#[skills]`, `#[turns]`, and `#[intent_with(obj)]` (defaults for any
  of these from an object's fields, Ex. a type with house defaults).
- **Checks can be intents:** an intent's code given a function (a parameter of type `fn`) calls it through a gate,
  `self.call_given(f, [args])`, since it's outside its sandbox.
- **Every call (`#[each]`):** a model does the intent on each call, its text (worked out with the call's arguments) as
  the prompt, the intent's `calls` and `tools` as tools and `reads` as JSON, and its answer is the result (text for a
  `str`, else JSON).
- **Ahead of time, and with no model:** `build_intents(within)` writes the intents an Ai runs without running them
  (from a `#[load]` function: when the document loads, after the host gave it network and keys); `write: false` has an
  Ai only run what was written (an unwritten intent is an `intent` error), so a document can be built in CI and
  shipped with no model at runtime; `check_intents(within)` checks what was written again (Ex. from a `#[test]`).
  `intent_source(func)` is the code; `forget_intent(func)` drops it.
- **Live:** `official/ai/live/intent.ts` has a real model (Anthropic) write intents and prints what it wrote.
- **Tests:** `tests/intent.stof`, with a mock model (written once and run without a model, examples and checks that
  must pass, a check that's an intent, grants and the sandbox, a changed intent, built ahead and run without writing,
  an Ai that doesn't write, every-call intents, defaults from an object, a whole object to call, libraries beyond the
  defaults, errors).

### Types as handlers: `Fn::call_on`

- **`Fn::call_on(func, on, ..)`** and **`Fn::call_expanded_on(func, on, ..)`:** call a function with `self` as `on`,
  when `on` has it (its own, or its type's, or theirs), the same as `on.name(..)` would. Anything else is an error, so
  it can't run a function against an object it doesn't belong to. Tests: `call_on`,
  `call_on_an_object_without_the_function`.
- **`@formata/ai`: a type's hooks and tools work for its instances,** with the instance as `self` (an instance's own
  function replaces its type's with the same name), so a `#[type] Meter` can be every customer's handler. Before, only
  an object's own functions counted. `<Ai>.hooks` keeps a type's hook as `(func, instance)`, and `<Ai>.run_hook` calls
  either kind. Test: `a_types_hooks_and_tools_run_for_its_instances`.

### `@formata/ai`: models, tools, agents, and hooks in Stof

The AI package, in `official/ai` (see its README): plain Stof on the primitives below, so it runs the same in every
host. Its `pkg.stof` imports `ai.stof`, which declares the `Ai` type and imports the adapters (`adapters/mod.stof`)
and, with the test profile, the tests (`tests/mod.stof`). `official/mod.stof` imports the official packages, and the
repository's `pkg.stof` imports it, so `stof test` here runs their tests with Stof's.

- **The `Ai` type:** an Ai holds its own providers and settings (`providers`, `max_result`, `turns`, `tool_calls`):
  declare one (`Ai ai: {}`) or make one (`new Ai { turns: 20 }`), and extend the type to change any function (the
  original is `self.name<Ai>(..)`). Functions that need no instance are static: `<Ai>.hooks`, `<Ai>.tools`,
  `<Ai>.tool`, `<Ai>.plain`, `<Ai>.json`, `<Ai>.usage`, `<Ai>.estimate`, `<Ai>.failure`, ...
- **Providers and one format:** `ai.provider(name, config)` configures any number of providers; a model is named
  `'provider/model'`. Requests, responses, messages (text, image, tool_call, tool_result, and thinking parts), stream
  events, usage (`input`, `output`, `cache_read`, `cache_write`, `reasoning`), and errors (`kind`, `message`, `retry`,
  `status`) have one shape for every provider.
- **Calls:** `ai.chat(request, handlers)` (streamed when there are event hooks), `ai.stream` / `ai.next` / `ai.close`
  to read a stream, and `ai.count` (the adapter's count, or an estimate).
- **Tools:** `#[tool(..)]` functions, with JSON schemas from their signatures (types, units, unions, defaults);
  `<Ai>.tools`, `<Ai>.tool`, and `ai.run_tools`. Calls run at the same time (unless `parallel` is false), async
  functions are awaited, and a bad argument, a thrown error, or an unknown tool is an error result the model sees.
  Only the tools a call offered can run.
- **Agents:** `ai.agent(request, handlers)` loops model calls and tool calls with `turns`, `tool_calls`, and `time`
  limits, cancelling (`ctx.run.cancel`), and a result for every tool call, so a stopped run can go on.
- **Hooks control every step:** `#[ai-before]` (change the request: max_tokens, tools, model to route; or refuse),
  `#[ai-after]` (settle usage), `#[ai-error]` (release: every call that ran its before hooks ends with the after or
  the error hooks), `#[ai-event]`, `#[ai-approve]` (refuse or change a tool call), and `#[ai-result]`. They're
  collected once per call or agent run, and `<Ai>.hooks(..)` collects them once for many calls.
- **Adapters are types** extending `AiAdapter` (`request`, `response`, `event`, `error`, and `count` and `send`, whose
  defaults mean "estimate" and "send over HTTP"): `OpenAIChatAdapter` (Chat Completions: OpenAI and compatible
  providers and local servers), `AnthropicAdapter`, and `MockAdapter` (answers from a script, for tests and demos), by
  name in `<Ai>.adapters`. Extend one to change a part (Ex. a provider's usage fields).
- **`anthropic`** (Messages API, `anthropic-version: 2026-10-21` by default): the key as `x-api-key`, alternating turns
  (tool results in the user's turn), thinking sent back with its signature, `native` parts for blocks with no common
  form (redacted thinking, server tools), usage with cache reads and writes (and `cache_write_1h`), the free token
  counting endpoint for `count`, and errors by the API's type (spend caps and billing are `quota`). Caching and
  thinking are turned on with `options` (`cache_control`, `thinking`).
- **Retries and fallback:** an error that says trying again can help is tried again (`retries`, 2 by default) after
  a wait (the server's `retry-after`, or exponential backoff with jitter, up to `max_delay`), then the request's
  `fallback` models are tried in order (at once for auth, quota, and too_long). A bad request, a refusal, a cancel, or
  a failing hook ends it, and nothing is tried again once an event reached a hook. Each try is a whole call with its
  own hooks (`ctx.attempt`, `ctx.attempts`, `ctx.tried`, and a `retry` event), and an agent run keeps the model that
  answered (`run.model`).
- **MCP servers:** `McpServer` (in `mcp.stof`) is a client for remote MCP servers over Streamable HTTP. `tools()`
  gives the server's tools for a request (`prefix` keeps two servers' names apart), and a tool call in `chat` or
  `agent` runs on the server through the approve and result hooks; `call`, `resources`, `templates`, `read`,
  `prompts`, `prompt` (as request messages), `discover`, and `request` for anything else. It speaks 2026-07-28
  (stateless, `_meta` and the `Mcp-Method`/`Mcp-Name` headers on every request, JSON or SSE answers), mirrors
  `x-mcp-header` parameters as `Mcp-Param-*` headers (base64 when needed; tools with invalid annotations are left out,
  in `rejected`; a header mismatch reads the tool again once), and falls back to the `initialize` handshake and its
  session for 2025-11-25 back to 2025-03-26 servers. The key is a host secret sent as a bearer token, and a refusal
  (401, or 403 for missing scopes) carries what a host needs to run an OAuth login: `challenge` (the WWW-Authenticate
  Bearer parameters: `resource_metadata`, `scope`, `error`) and `resource` (the server's URL). Not yet: stdio, the
  OAuth login itself (a host API), subscriptions, and progress notifications.
- **`openai`** (`OpenAIResponsesAdapter`, OpenAI's Responses API): stateless (`store: false`, the whole conversation
  each call), with encrypted reasoning kept as a native part holding the reasoning item and sent back in place, its
  summary as a thinking part, each message's `phase` kept on its text parts and sent back, and a tool call's item id
  (`item_id`) kept and sent back. Flat function tools, `instructions`, `max_output_tokens`, usage with cached input and
  cache writes, refusals as text, built-in tools' items as native parts, and errors from the HTTP status, an `error`
  event, or a failed response. A provider's `store: true` lets OpenAI keep responses instead.
- **Hosts:** `chat`, `agent`, and `count` take the request as a map (JSON from a host) and give the response or run
  back as a map, dropping everything the call made, so `await doc.call('ai.chat', {...})` works from any host
  (`toPlain`, new in the TypeScript SDK, turns Stof's `Map`s into plain objects). Providers the host runs:
  `doc.aiProvider(name, provider)` in TypeScript (an async generator, or any iterable, of common events) and
  `doc.ai_provider(name, provider)` in Python (a generator or any iterable) give the document the `AiHost` library
  (`open`, `next`, `close`), which the new `host` adapter (`HostAdapter`) calls, streamed: hooks, tools, retries,
  fallback, and agents work with them as with any other provider, and a call that ends early closes the host's
  generator. Any adapter can stream a call's events itself the same way: `send` gives true, then `next(ctx)` gives
  events and `close(ctx)` stops it. `official/ai/live/anthropic.ts` checks the package against Anthropic's API from a
  TypeScript host with a real key.
- **MCP login (OAuth):** `doc.mcpLogin(options)` in TypeScript (`web/mcp.ts`) and `doc.mcp_login(...)` in Python
  log in to an MCP server as the MCP authorization spec says: the server's protected resource metadata (from its
  challenge, by asking the server, or the well-known URLs), the authorization server's metadata (RFC 8414 or OpenID
  Connect, its issuer checked), a client id (pre-registered, a Client ID Metadata Document, or dynamic registration),
  PKCE (S256, required), the `resource` parameter, the answer's state and issuer checked (RFC 9207), and the code
  traded for tokens. The document gets the access token as the McpServer's key, and `mcpRefresh` / `mcp_refresh`
  trade the refresh token for a new one. The host opens the browser (`authorize(url)` gives back the URL it came back
  to). Tested against a fake OAuth server in `tests/js/check.mjs` and `tests/python/smoke.py` (registration, PKCE
  checked by the server, refresh, a forged state, another issuer's answer, another issuer's metadata).
- **Built in:** the package is compiled (`official/ai/ai.bstf`, made by `stof run project.stof -a ai`, which `main`
  runs too) and built into Stof, so there's nothing to install. Stof code imports it with `import '@formata/ai'`
  (the crate's new `ai` feature, part of `full`, so the CLI and the Python module have it); a file in the package
  directory is used instead when there is one. TypeScript: `await doc.ai()` (the SDK ships it as its own module,
  `web/ai_bstf.ts`, imported only when `ai()` is first called, so bundlers split it off and browsers load it like any
  module). Python: `doc.ai()`. Rust: `Graph::load_ai()`. A document has it once: loading or importing it again is
  skipped. `tests/ai.rs` (`built_in`) checks the built-in package matches the source (every field and function, so a
  package change without generating it again fails), and the imports.
- **Skills:** a request's `skills` (`<Ai>.skill(text, files)` makes one from a SKILL.md: its front matter's `name`
  and `description`, its content, and its files) are listed in the system prompt by name and description, and the
  model reads the ones a task needs with the `read_skill` tool (a skill or one of its files), through the hooks like
  any tool; a skill with `inline: true` is in the system prompt whole. Tests: `tests/skills.stof`.
- **Live checks:** `official/ai/live/mcp.ts` checks the MCP client against DeepWiki's public server (its revision,
  tools, and a call), an agent using its tools (with an Anthropic key), and a server that needs an OAuth login
  (`MCP_OAUTH_SERVER`, in your browser). `official/ai/live/openai.ts` checks both OpenAI adapters (`openai_chat` and
  `openai`) against OpenAI's APIs: a call from the host, streamed events, an agent with a tool, and a wrong key for
  each, then the Responses API taking back encrypted reasoning, phases, and call item ids across turns, and cached
  input on a repeated prefix (`OPENAI_API_KEY`, `MODEL`). `live/package.ts` has what the live scripts share.
- **Guides:** `official/ai/docs/`: getting started, providers, tools and agents, hooks (metering, routing, allowing
  tools), MCP servers (OAuth included), and hosts (TypeScript, Python, Rust). Their examples run as written (the mock
  provider stands in for keys). They aren't in the package; the README stays the reference.
- **The Stof skill knows it:** `SKILL.md` (in `content/` and `plugin/skills/stof/`) has an AI section, and
  `references/ai.md` is the package's README (`npm run skill` in `web/` copies it, with the library references);
  `content/stof.zip` is rebuilt from the plugin's skill, and the plugin is 0.14.0.
- **Numbers from JavaScript hosts:** a JavaScript number is a float in Stof, so `max_tokens: 100` from a TypeScript
  host went out as `100.0`, which Anthropic refuses ("Input should be a valid integer"). Request bodies (`<Ai>.json`)
  now write whole floats as integers, all the way down (`<Ai>.whole`): JSON has one kind of number.
- **Parts and events for every adapter:** thinking parts keep a `signature` (event `thinking_signature`), an
  adapter can give a whole part (event `part`), Ex. a `native` one, text parts keep a message's `phase` (a new phase
  starts a new part), and tool call parts the provider's `item_id`.
- **Tests:** each test file is an Ai of its own. `tests/ai.rs` runs them (also one at a time, failing any that leaves
  objects behind), checks that the prod profile leaves the tests out, and makes calls over HTTP to a local server
  playing recorded Chat Completions and Anthropic responses and MCP servers, modern and legacy (`--features http`).

### A document can give its own keys

`Http::secret(name, key, hosts)` gives the document a key of its own, for the CLI (which has no host to give keys) and
your own scripts: `Http::secret('openai', env('OPENAI_API_KEY'), ['api.openai.com'])`. It goes only to its hosts, like
a host's key, and the placeholder is the same, so `key: 'openai'` on an AI provider works either way. A key the host
gave with that name wins (the document's is ignored, and a host's key given later replaces it), so the same document
runs in an app with the app's key. The document has the key, so this is for documents you wrote; a confined sealed part
can't give keys. Like the rest of `Http`, it's there once the host allows `Http`: the CLI does before it
parses (so an `#[init]` function can give keys), and an app gives a document its keys after `allowHttp`. `Http::secret(name)` is unchanged.

- **Rust:** `HttpSecret` has `document` (whether the document gave it).
- **TypeScript:** Stof adds the document's keys to `Http.fetch` and `Http.stream` calls (after the confined part's
  hosts), and the SDK uses them when the host gave no key with that name.
- **Tests:** `document_secret_goes_to_its_host`, `document_secret_keeps_its_hosts`, `host_secret_wins`,
  `confined_part_cant_give_secrets`, and a check.mjs check.

### Built-in packages, and bstf of one object

- **`Graph::register_package(name, bstf)`** (JS: `registerPackage`): a package without a file. `import '@name'` uses
  it when the package directory has no file for it (or the document can't read files), once per document.
- **A bstf of one object** (`blobify('bstf', self.package)`) imported into an object brings that object's contents.
  Before, nothing came: only a main root was absorbed, and such a bstf has none.

### Caught errors stay quiet

The runtime printed an "await error" report each time an awaited process failed, and a timeout report each time an
await or sleep ran out of time, even when the code caught the error: retries, fallbacks, and any `try` around an
`await` printed noise. Nothing is printed there now. An error nobody catches is reported as before, and its report
now says where it started: an awaited process's frames follow the caller's, under "in the awaited call:".

- **A thrown map or list reads as data** in the message a host sees: `error thrown: {kind: "auth", status: 401}`,
  not Rust's debug form (`Map({Inline(Str("kind")): ..})`). Test: `error::tests` (`thrown_values_read_as_data`).
- **Rust:** `Error::AwaitError` carries the awaited process's frames: `AwaitError(Box<Error>, Vec<String>)`.
- Test: `runtime::stop_tests` (`an_awaited_error_says_where_it_started`).

### TypeScript SDK: doc.ts in three files

`web/doc.ts` keeps the document (`StofDoc`); the Http library it gives documents (fetch, streams, keys, and the host
checks) is in `web/http.ts`, and the AI host providers (`aiProvider`) and `toPlain` in `web/ai.ts`. Nothing about the
API changed: `doc.js` exports the same names.

### `Std::random`

`random(min = 0, max = 1)` gives a float from `min` (included) to `max` (not included), from the system's secure
random generator (through `nanoid`, so it needs no new dependency and works in every build, wasm included). Ex. jitter
for a retry's wait: the AI package uses it. Test: `libs/std.stof` (`random_numbers`, `random_range_errors`).

### A value thrown in an async function reaches the caller's catch

`try { await self.load(); } catch (e: map) { .. }` now receives the value `load` threw, as it would without the
await; before, the catch got the error's debug text (`'AwaitError(Thrown(..))'`). A runtime error's code is also the
same as without the await (Ex. `'NullArithmetic(..)'`, not `'AwaitError(NullArithmetic(..))'`). The message (the
second catch variable) is unchanged: it still says the error came from an awaited process. Test:
`lang/async/mod.stof` (`thrown_values_through_await`).

### An await that can't resolve is an error; a test that never finishes fails

- **Awaiting a promise again** (a promise gives its result to one await), or awaiting a promise from another call,
  used to wait forever: the call ended with "not implemented", and a test hung there counted as passed. It's now an
  error the awaiting code can catch: `PromiseLost` ("this promise can't resolve: it was already awaited ..., or it's
  from another call"). It's checked only when nothing else is running, so busy steps cost nothing.
- **The test runner** counted every test that didn't fail as passed, including tests that never finished (Ex. two
  processes awaiting each other). A test passes now only when it finished; the rest are reported as unfinished and
  fail.
- Tests: `lang/async/mod.stof` (`awaiting_twice_is_an_error`), and `runtime::stop_tests` (`a_promise_from_another_call`,
  `an_unfinished_test_fails`). Limitr's 395 tests pass on it.

### AI layer foundations: streaming HTTP, keys, and stopping calls

The runtime pieces the AI package (`official/ai`) and Limitr's routing build on. Spec: "Stof AI Layer — Design Spec".

- **`Http::stream`, `Http::next`, `Http::close`:** `await Http::stream(url, ...)` takes `Http::fetch`'s arguments plus
  `idle` (the most time between chunks) and returns once the status and headers are in (the same map, with no
  `bytes`). `await Http::next(resp)` gives the next chunk as a blob, or with `'sse'` the next server-sent event as a
  map (`event`, `data`, `id`), and null at the end; an error (too large for `max`, `idle` passed, the connection
  dropped) is thrown once. `Http::close(resp)` stops the download. A stream belongs to its document and to the host
  call that opened it: any process in that call can read it, and it closes once the call is over. Natively a
  background task reads into a 64-chunk buffer, so a slow reader slows the download instead of filling memory;
  without tokio, `next` reads from the connection. Server-sent events are parsed in Rust, by the same parser in every
  host (the JS host uses it through `StofSse`).
- **`Http::secret(name)`, keys code can use but not read:** the host gives `secret(name, key, hosts)` (Rust
  `Graph::http_secret`, Python `doc.secret`, JS `doc.secret`; and `remove_secret` / `removeSecret`). `Http::secret`
  gives a placeholder (`{{stof.secret:name}}`); the host puts the key in its place in header values and `bearer`
  only, and only for that key's hosts. A request carrying it anywhere else, or naming a key that isn't there, fails.
  A request with a key follows redirects only on the same host natively and in Node (reqwest strips `Authorization`
  on other hosts, but not custom headers like `x-api-key`), and none in browsers.
- **Stopping a call from the host:** `CallToken` (Rust): `Runtime::call_stoppable` / `call_source_stoppable` /
  `eval_stoppable` take one, and `token.stop()` from any thread ends the call's processes at their next step (busy
  loops included, checked with the clock every 256 instructions), closing its streams; the result is void. Python:
  `doc.call(.., id='run-1')` and `doc.exit('run-1')` from another thread (it returns None). JS: `doc.call` is unchanged;
  `doc.procCall(path, args, options)` gives `{ id, result }`, and `doc.exit(id)` stops it, even before its first step
  (its result is undefined).
- **A call's own time limit:** a long run (Ex. an agent's loop) gets its own limit in place of the document's max
  execution time (2 minutes by default), and every other call keeps the document's. Rust: `CallToken::with_limit(..)`
  (`None` for no limit). Python: `doc.call(.., timeout=1800)` and `call_source(.., timeout=..)`, in seconds
  (`math.inf` for none). JS: `doc.procCall(path, args, { timeout: 30 * 60_000 })`, in milliseconds (`null` for none).
  Async processes the call starts share its limit.
- **JavaScript: a busy loop no longer freezes the page.** A step ran a process until it finished or waited, so a loop
  with nothing to wait on held the event loop until the max execution time (2 minutes by default). The JavaScript
  host's calls now hand back control every 20ms (`Runtime::slice`, between instructions), so timers, other work, and
  `doc.exit(id)` get their turn. Native calls are unchanged.
- **`await` binds to the value right after it**, like `typeof`, `!`, and `-`: `await x == null` is
  `(await x) == null`, and `await a() + await b()` adds the two results. Before, it took the whole rest of the
  expression, so `await x == null` awaited the comparison (`false`). A call chain is still one value, awaited whole
  (`await self.open().next()`, as in JavaScript), and `await async { .. }` awaits the block it starts. Code that meant
  to await a larger expression needs parentheses: `await (a ?? b)`. Tested in `lang/async` (`await_binds_tightly`).
- **`Fn::params(func, true)`:** each parameter as a map: `name`, `type`, `default` (whether it has one).
- **JS: request times and sizes keep their units:** `Http.fetch(url, timeout = 500ms)` waited 500 seconds in JS
  (a JS number has no units); `timeout` and `idle` now arrive in seconds and `max` in bytes, as natively.
- **Error messages from requests** include their cause (Ex. why a redirect wasn't followed), not only reqwest's
  outer message.
- Measured for the AI package: parsing a streamed event's JSON into a `using` object and dropping it costs about
  11 us, so the package uses `parse` and `stringify` (no new JSON functions).
- The Http import test that reads a PNG only reads it with the "image" feature (`served::any_format` runs without it).
- Tests: `http::tests` (keys, streams, SSE split anywhere, limits, closing, hand-off between processes, stopping),
  `http::sse` (the parser), `runtime::stop_tests`, `libs/fn.stof` (`params_detailed`), `tests/python/smoke.py`
  (AI primitives), and `tests/js/check.mjs` (the same for the JS host).
- **Rust:** `HttpIns::SendRequest` takes a bool (streamed); `ProcEnv::stop`, `Runtime::stop` / `set_stop`.

### Assignment gaps closed, `++`, `--`, and `??=`

- **Compound assignment on an item or a computed field:** `l[i] += 1`, `m['k'] *= 2`, `t[0] -= 1`, `nested[0][1] <<= 2`,
  `self.customer(id).count += 1`, and `objs[0].inner.n -= 1` work as `x op= v` does on a variable. What's before
  the place is evaluated once (`f()[i()] += 1` calls `f` and `i` once), then the current value (an object's own
  `get`, or its library's), then `v`, then the place is set (`set`). Binary operators no longer take the start of a
  compound assignment (`m['b'] <<= 2` was a parse error).
- **Destructuring assignment:** `[a, b] = [b, a];` swaps (the whole value is taken first), `(key, value) = pair;`,
  `[self.first, _] = list;`, and nested `[a, [b, c]] = ...` assign variables or fields that exist, as `a = v` does
  (a list taken apart is copied, and a constant can't be assigned). A missing item is null.
- **`Tup.set`:** `t[i] = v` sets a tuple's item, as a reference to it (`&t[i]`) already could. Its length never changes.
- **Increment and decrement:** `x++` and `x--` add or subtract 1 and give the value before; `++x` and `--x` give the
  value after. On a variable, a field, an item (`l[i]++`, `m['k']--`), or a field of a computed object
  (`self.customer(id).count++`), with what's before the place evaluated once, as in a compound assignment. A number
  only (anything else, null included, is an error), and a constant can't change. `++` on anything else (`5++`,
  `self.f()++`) is a parse error that says so; `--5` is still `-(-5)`.
- **Null assignment:** `x ??= v` assigns `v` when `x` is null, and only then evaluates it (null only: `0` and `''`
  stay). In the same places as `++`; a field that isn't there is created, as `=` does. It gives the place's value
  after, so `(groups[k] ??= []).push_back(x)` adds to the list in the map (assigning stores a copy of a collection).
  The rest of the expression is the value (`x ??= a ?? b`). `5 ??= 1` is a parse error that says so.
- **A hyphen in a name needs a letter, digit, `_`, or `@` after it:** `my-field` and `api-key-2` are names as before,
  but `i--` is now `i` then `--` (it was a name, `i--`), and `a--b` is `a--` then `b`. A name can't end in a hyphen.
- **A `for` loop's third part can be any expression** (`for (let i = 0; i < n; i++)`), not only an assignment. Its
  value isn't kept.
- Tested in `lang/assignment.stof` (`compound_assignment_on_items`, `compound_assignment_on_computed_fields`,
  `destructuring_assignment`, `tuple_items`, `increment_and_decrement`, `increment_fields`, `increment_errors`, `null_assignment`,
  `null_assignment_errors`), which
  fail on 0.13.0, and `parser::ident` (`hyphens`).
- **Rust:** new instructions `CompoundAssignIns` (with `CompoundTarget::Index` or `Field`), `DestructureAssignIns`,
  `StepIns` (with `StepTarget::Variable`, `Index`, or `Field`), and `NullAssignIns`.

## 0.13.0

### Performance: instructions run in frames

A process ran its instructions from a queue: each one moved into a history as it ran, an instruction that expands
(a block, `a + b`, an `if`, a call) pushed its parts onto the front every time it ran, and a loop copied its test and
body back in on every iteration. Jumps (`break`, `continue`, `return`, a caught error) scanned for their tag.

- **Frames:** a process now runs a stack of frames, each a list and a position in it. An expansion runs as a frame
  on top, a loop goes back by moving its frame's position, and a jump moves forward to its tag (in the frames it's
  in), with each frame remembering where its jumps land.
- **Flattened once:** instructions that always expand the same way (blocks, operators, `if`, `return`, `??`) are
  replaced by their parts when a frame is made, so they don't expand as they run. A function's body is flattened on
  its first call and shared by every call after, so a call no longer copies it.
- **One instruction for an op with a simple right value:** `x * 2` or `total + step` (a literal, or a local
  variable) runs the op with that value directly, instead of putting it on the stack first (`Base::BinaryLit`,
  `Base::BinaryVar`; a name that isn't a local variable loads as before).
- **Paths from self or a local variable** (`self.count`, `user.name`) are looked up without splitting the path and
  joining the rest again; **a loop's test** is one instruction (`Base::CtrlLoopTest`); and **a comparison reads a
  local variable as it is** (`i < n`, `Base::LoadShared`) instead of copying it first.
- **Calls do less:** a call starts and ends in one step each (`Base::EnterCall`, `Base::ExitCall`, in place of a
  function literal, `Dup`, `PushCall`, `PushReturn`, and `PopCall`, `PopReturn`), puts its stacks back in one step
  (`Base::PopUntil`), and binds its parameters with instructions made once per function (`Func::binds`).
- **Measured** (`bench/`, before and after, alternating runs): a numeric loop 2.2 times faster, recursive calls 1.9,
  field access 1.7, closures 1.6, lists 1.5, method calls 1.5, library-heavy work (maps, sort, strings) 1.2 to 1.3,
  and a Limitr `allow()` 1.2. Every test passes unchanged except where behavior changed on purpose (below), plus new
  ones for jumps in shared, recursive code, every op with a literal or variable on the right, paths from self and
  local variables, and `using` values when returning from inside a loop.
- **Rust:** `Instructions` has `frames` (and `entry`, `markers`) instead of `executed`; `back_to` returns whether it
  found the tag, and `kill_back_to` is gone. `Instruction` has `expand_static` (default none), and `Func` has `flat`
  and `param_binds` fields (made with `Func::new`, or `..Default::default()`). New: `instruction::flatten`;
  `Base::Run`, `BinaryLit`, `BinaryVar`, `CtrlLoopTest`, `LoadShared`, `AssignOp`, `EnterCall`, `ExitCall`, and
  `PopUntil` (at the end of `Base`, so BSTF is unchanged); `Variable::unshared`; `Func::binds`; and each op's `_val`
  form on `Variable` (Ex. `add_val`), taking the right value as a `Val`.

### Performance: smaller values

- **A value (`Val`) is 40 bytes instead of 96:** the large or rare kinds keep their contents in a box (a list's or
  tuple's items, a version's parts, a promise's type, a prompt), so they no longer set the size of every value on the
  stack, in a variable, or in a list. Tested in Rust (`val_stays_small`). Measured against the frames work above:
  neutral to slightly faster everywhere, lists included (the box costs one more allocation per new list).
- **BSTF from 0.12 still loads:** a document compiled by Stof 0.12.0 (`formats/compat-0.12.bstf`, with every kind of
  value, a typed field, nested objects, and functions) is loaded and run by the tests, so a compiled document keeps
  working through this redesign. A box is written as its contents, so BSTF doesn't change.
- **Rust:** `Val::List(Box<Vector<..>>)`, `Val::Tup(Box<Vector<..>>)`, `Val::Ver(Box<SemVer>)` (`SemVer` is the
  tuple of five parts it held), `Val::Promise(SId, Box<Type>)`, and `Val::Prompt(Box<Prompt>)`. Make a version with
  `Val::version(major, minor, patch, release, build)`, and a list with `Val::List(Box::new(items))` (or
  `items.into()`). Iterate a list's items with `items.iter()`.
- **A variable (`Variable`) is 32 bytes instead of 96:** its declared type is shared (`vtype: Option<Arc<Type>>`), so
  a typed declaration, a typed parameter, or a `for` loop's index takes the instruction's type instead of copying it.
  Tested in Rust (`variable_stays_small`). `Base::DeclareVar` and `DeclareConstVar` hold an `Arc<Type>`, written as
  the type, so BSTF doesn't change.
- **Plain values are held in place:** a number, string, bool, version, or object or function reference that only one
  variable holds is kept in the variable itself, not in a shared, locked cell, so loading a local, an op's result,
  a literal, and a comparison allocate nothing. A value others can hold still gets a shared cell: collections, field
  values, and a variable behind a reference (`&x`), captured by an arrow, or used as a method's receiver (a library
  function can change it in place, Ex. `s.push(x)`); the variable's value moves into one the first time. Nothing
  changes in what runs: new tests in `lang/assignment.stof` (references to locals, references as arguments, method
  receivers, arrows, a plain value that becomes a list, field references, ops on locals) pass on the old runtime
  and the new one. Measured against the step before: a numeric loop 1.4 times faster, lists 1.2, field access 1.2,
  strings 1.1 (`Variable` is 56 bytes, holding the value itself, instead of 32 with a pointer to it).
- **Rust:** a variable's value is a `Cell` (`Inline(Val)` or `Shared(ValRef<Val>)`), written as before, so BSTF
  doesn't change. `read()` returns a `ValRead` and `write()` a `ValWrite`, which deref to the value either way.
  New: `Variable::load(by_ref)` (a load that can share the value), `share()` and `into_shared()` (move the value into
  a shared cell), `is_shared()`, `settled()`, and `SymbolTable::load` and `share`. `cast` and the ops (`add`,
  `add_val`, ...) take `&mut self`. `Field::new` always puts the value in a shared cell.
- **Cheaper scopes:** a scope is a short list of variables, searched newest first, that shares each declaration's
  name with its instruction, instead of a hash map with a new `String` per declaration. Measured against the step
  before: method calls 1.2 times faster, lists and loops 1.06. Tested with a scope of many variables, shadowing,
  and an arrow that captures from it (`lang/funcs/scoping.stof`). `SymbolTable::insert` takes `impl Into<ArcStr>`.

### Performance: native calls

A call was about 15 instructions built for it each time it ran (entering the call, the scope, each parameter, self,
the return check, the stacks to put back, ...), several allocations, and its arguments flattened again on every call.

- **One step to start a call:** after its arguments, `CallIns` enters the call (the call stack, sealed parts, the
  return tag), pushes the function's scope, binds the parameters, pushes `self`, and records what the call's end puts
  back (`proc::CallRecord`: its try, loop, and scope depths, and whether it pushed `self`). The function's body and
  its epilogue (the return tag, the return check and cast, and putting the stacks back) run as frames, both made once
  per function and shared by every call (`Func::epilogue`).
- **Nothing is cached about which function a call finds, or its `self`:** each call still finds them, so the same
  call site can reach a different function or object each time. A call's arguments are flattened once per call
  site (they never change). A catch drops the records of the calls an error unwound, with the rest of their state.
- **The old expansion stays for what a native call doesn't cover:** async calls (spawned with their expansion), and
  calls that use a parameter's default (it runs inside the function before `self` is pushed).
- **Flattening skips lists with nothing to flatten:** a frame made from an expansion no longer copies it.
- **Measured** against the step before: recursive calls 1.4 to 1.5 times faster, method calls 1.1, a Limitr
  `allow()` 1.1 (other benchmarks the same). Tested in a new `lang/funcs/calls.stof` (errors unwinding calls from
  inside loops, returns from loops several calls deep, calls that find a different function each time, functions
  made at runtime, calls in async code, defaults and return types) and a Rust test of the call depth limit, all
  passing on the runtime before too; `stof run` and `stof test` print the same as before (error frames, call
  stacks, traces).
- **Rust:** new `CallIns`, `CallRecord` (`ProcEnv::call_records`), `Func::epilogue`, `Func::body_code`, and
  `instructions::CALL_RETURN_TAG`; `Base::FinishScopes` and `FinishSelf` (at the end of `Base`); `FuncCall` and
  `Func` have a cache field each (`flat`, `call_end`: `Default::default()` in a literal).

### Performance: library calls

A call to a library function (Ex. `items.push_back(x)`, `m.get(k)`, `s.split(',')`) copied the whole function from
the graph every time, its docs included, made a cast for each typed parameter and three instructions to put the stacks
back, split its path (`items.push_back`) into parts and joined them again, and made an instruction for the value it
was on.

- **Shared, not copied:** the graph keeps each library function as an `Arc<LibCall>`: the function, with the casts and
  declarations every call to it uses made once. One instruction puts the stacks back.
- **Each call site works out its path once** (`items.push_back` is the variable `items` and the method `push_back`),
  alongside its flattened arguments (`FuncCall::site`, a `CallSite`). Which function and library a call finds is
  still found on every call. A path is checked for `::` only when it has a `:`.
- **The value a method is on goes straight onto the stack,** cast to the first parameter's type as an argument is,
  instead of through an instruction made for it.
- **A cast to the type a value already has** (most casts: arguments, declared variables) only reads the value.
- **Measured** against the step before: map-heavy code 1.3 times faster, strings 1.4, lists 1.2, and a Limitr
  `allow()` runs 8% fewer instructions (counted with callgrind: timings on this machine vary too much to show it).
- **Rust:** `Graph::libfuncs` holds `Arc<LibCall>` (it derefs to the `LibFunc`), `Graph::libfunc` returns
  `Option<Arc<LibCall>>`, and `remove_libfunc` and `remove_lib` return them. `FuncCall`'s cache field is `site`
  (`Default::default()` in a literal).

### Changed (Rust): a variable's value is reached through methods

`Variable.val` is private, so how a variable holds its value can change without touching the code that uses it (the
next steps keep numbers and other plain values out of a shared cell). Nothing changes in what runs.

- **Read and write:** `var.read()` (a read guard), `var.write()` (a write guard; takes `&mut self`), and `var.get()`
  (a copy of the value), in place of `var.val.read()`, `var.val.write()`, and `var.val.read().clone()`.
- **The cell itself,** for code that keeps or compares it: `into_cell()` (the value as a `ValRef` to put in a
  collection), `cell()` (another handle to it), `duplicate_cell(by_ref)` (as a load makes it), `same_cell(&other)`,
  `would_hold(&item)` and `would_hold_var(&other)` (would it hold itself), and `with_val(val)` (the same variable
  with a new value in a cell of its own).
- **stof-cli** reads field values with `get()`, which builds against this and against 0.12.

### Changed: assignment gives a variable a new value

`a = x` gave `a` its new value by writing it into the value `a` held, so anything else holding that value saw the
change: after `let a = [1]; const b = a; a = [9];`, `b` was `[9]`, and assigning a list parameter (`l = [0]`) changed
the caller's list. Now assignment works as in most languages:

- **`a = x` gives `a` a new value**; anything that held the old one keeps it (`b` stays `[1]`). This is the same for
  lists, maps, sets, tuples, and prompts as it always was for numbers and strings, and for fields too.
- **Declaring and passing share a collection, assigning copies it.** `const b = a`, `let b = a`, and an argument
  share `a`, so a change in place (`push_back`, `insert`, and `+=`, `-=`, ...) shows wherever it's held, as in
  Python: `p += 'text'` in a function adds to the caller's prompt. Assigning takes a copy: `b = a`, `self.f = a`
  (a field that's there, or one the assignment makes, which shared `a` before), and `l[0] = a` (see indexing).
  `copy(a)` is a copy anywhere. Methods (`push_back`, `insert`, `replace`) store the collection itself.
- **A reference (`&a`, `&self.x`, `obj.get('x')` by reference) is the same variable or field:** assigning through
  it changes `a`, as before, and now assigning `a` changes what the reference sees too (after `let r = &n; n = 3;` or
  `let r = &self.x; self.x = 3;`, `r` was still the old value). A reference to a sealed field is still a copy.
- **An arrow function and the function it's in share a variable:** an assignment in either is seen by the other, as
  before.
- **What was taken before an assignment keeps its value,** for references and arrows too: after
  `let a = [1]; const b = a; let r = &a; a = [2];`, `r` is `[2]` and `b` is still `[1]` (`b` saw the new list
  before, when the variable was shared with an arrow or a reference).
- **A variable can take a value that holds its old one:** `l = [l]` makes `[[1]]` (it was an error, since writing in
  place would have made the list hold itself), through a reference too (a field's included).
- **Compiled documents (BSTF)** keep their old compound assignments until they're compiled again (`x += y` now
  compiles to `Base::AssignOp`).
- Tested in a new `lang/assignment.stof` (every kind of value, references both ways, arguments, fields, typed
  variables, constants, arrows, two arrows sharing a variable, captured variables by reference, references to
  fields both ways, and fields exported after a reference to them), which fails on the old runtime.
- **Rust:** a variable shared with an arrow or a reference is a `Cell::Boxed` (one box holding its current cell,
  shared by every holder; `Variable::box_up`, `is_boxed`), in place of the `shared` flag, which is gone. A field
  referenced from code is boxed too (`Graph::field_ref`); a boxed field is written as any other. `share()`
  returns the cell (`ValRef<Val>`). `parking_lot` is used with its `arc_lock` feature.

### Changed: indexing is by key, with `get` and `set`

Indexing called `at`, the function a `for` loop calls, so a map or an object was indexed by position (`m[0]` was its
first entry as a `(key, value)` tuple) and `m['a']` was an error. Indexing and loops are now separate:

- **`x[k]` is `x.get(k)`, and `x[k] = v` is `x.set(k, v)`:** by key for a map (`m['a']`, `m['a'] = 1`), by name for
  an object (`obj['name']`, `obj['name'] = v`), and by position for a list, tuple, string, blob, prompt, or set
  (`list[1]`, `list[1] = v`). `&x[k]` is `get` by reference: a reference to an object's field is the field itself.
- **A `for` loop still uses `len` and `at`** (by position), so an object can define how it's indexed (`fn get(k)` and
  `fn set(k, v)`) and how it's looped over (`len` and `at`) on its own.
- **`x[k] = v` assigns, as `a = v` does:** the item gets a new value, so a list given this way is a copy
  (`l[0] = x; x.push_back(1);` leaves `l[0]` as it was, and `l[0] = l` makes `[[...]]`), where the methods
  (`push_back`, `insert`, `replace`) share it, as before.
- **New:** `List.set(list, index, value)` (an index that isn't in the list, past its end or negative, is an error,
  where `replace` keeps to the list's ends), `Map.set` (`insert`, with the value assigned), and `get` for lists, tuples, strings,
  blobs, prompts, and sets (the same as their `at`). `x[k] = v` works on a variable, a field, a nested item
  (`self.items[2][0] = v`), or any expression's value (`f()[0] = v`); what `set` returns isn't kept.
- **Breaking:** `m[0]` and `obj[0]` are the key `0` and the field `0`, not the first entry: use `m.at(0)` and
  `obj.at(0)` for an entry by position. Documents compiled to BSTF keep their compiled `at` calls, and run as before.
- Tested in `lang/assignment.stof` (`index_assignment`, `index_assignment_errors`, `index_by_key`,
  `objects_define_indexing_and_loops_separately`, `index_by_position`); `libs/obj.stof` takes a field's value by
  position with `.at(0)`. Limitr's tests (two lines) do the same.

### Changed: a reference to an item is its place in the collection

`&list[i]`, `&tuple[i]`, and `&map[k]` referred to the item's value, so assigning the item (`list[i] = v`) left the
reference with the old value, and a copy of a list made before a `swap` of its items was changed by the swap. Now a
reference to an item refers to its place, as a reference to a variable or field does:

- **Both ways:** assigning through the reference puts a new item in its place (`let r = &l[1]; r = 5;` makes `l[1]`
  5), and assigning the item changes what the reference sees (after `l[1] = 7` or `l.set(1, 7)`, `r` is 7). The
  same for maps (`m[k] = v`, `m.insert(k, v)`) and tuples.
- **A place, not a value:** a reference reads what's in its place now (after `l.pop_front()`, `&l[0]` reads the old
  `l[1]`). A place that's gone reads null: a list index past the end can't be assigned (an error), and a key a map no
  longer has is put back when the reference is assigned.
- **What was taken before keeps its value:** `const one = l[0]` and a copy of the list (`l + []`) keep their items
  when the item is assigned through a reference or swapped (`swap(&l[0], &l[1])` puts each value in the other's place).
- **Collections in collections are still shared:** `outer[0].push_back(x)`, and through a reference (`r.push_back(x)`,
  `r += [x]`), change the list in `outer`. A reference to an item of an item (`&outer[0][1]`) is to its place in that
  inner list.
- **`for (let v in &list)`, `v += 1`, and functions given `&l[i]`** assign the item in its place, as before.
- **A set's items** (`&set.first()`, `&set[i]`) are values, not references: an item of a set can't change in place
  (it would be out of order).
- `&map.first()`, `&map.last()`, `&map.values()`, and `&map.at(i)` still give references to the map's values.
- Tested in a new `lang/items.stof` (both ways for lists, maps, and tuples, places that are gone, values taken
  before, copies and swaps, nested collections, op assignment, references as values and arguments, a map's values by
  reference, and a list that would hold itself), which fails on the old runtime.

### Performance: collection items

A list, tuple, map, or set kept every item in a cell of its own (an allocation, about 80 bytes for a number). Now a
plain value (a number, string, bool, version, or object or function reference) is kept in the collection itself, in
40 bytes, and only a collection inside a collection gets a cell. A document holding a million-item list and a
200,000-entry map peaks at 99 MB, down from 137 MB. Building and reading collections costs about the same (callgrind:
lists +1.7%, maps -0.5%), and a loop assigning every item through a reference about 7% more.

- **Rust:** `Val::List` and `Val::Tup` hold `Box<Vector<Item>>`, `Val::Map` an `OrdMap<Item, Item>`, and `Val::Set`
  an `OrdSet<Item>`. `Item` is `Inline(Val)` or `Shared(ValRef<Val>)`: `Item::new(val)` (in place for a plain value),
  `Item::from(cell)`, `read()`, `write()`, `get()`, `cell()`, and `share()`. A host that builds collections uses
  `Item::new(val)` where it used `ValRef::new(val)`. `Variable::from_item`, `into_item`, and `to_item` go between a
  variable and an item. A reference to an item is a `Cell::Slot` (`Slot { collection, key }`, with `SlotKey::Index`
  or `SlotKey::Key`); `Variable::resolved` gives an operation the item itself, before it locks the collection it
  changes.
- **Compiled documents (BSTF)** are unchanged: an item is written as its cell was.

### Performance: loops are made once

A loop made its code every time it started: new tags (formatted strings), the depths of the stacks it ends at, and
everything nested in it (each `if` in its body) laid out again, then freed when it ended. Now a loop's code is made
once and kept with it, as a function's body is: a running loop's entry (`LoopEntry`) keeps how deep the symbol table
was when it started, and `break` and `continue` find their tags on it. A loop in a function is laid out once, with
the function's body.

- Limitr's `allow` (2,000 calls): 19% fewer instructions with the changes below (8.89 billion to 7.17 billion).
  Every other benchmark has fewer too (1 to 6%).
- **Also:** a value's library (`list.len()` finds `List`) no longer makes the value's type (a tuple's was its items'
  types); an object's prototype is found without a set and a list; an object's names are hashed with `FxHash`; and
  a call whose value is used (Ex. `const x = f()`) runs in one frame, not one in another.
- Tested in `control/while.stof` (`Repeated`: a loop in recursion, run many times, in two processes at once, ended
  by a break after an error, and two loops with one label).
- **Rust:** `ProcEnv.loop_stack` holds `LoopEntry`s. `Node.data` is an `IndexMap<String, DataRef, FxBuildHasher>`.
  `WhileIns` has an `expanded` field (never stored). New instructions, at the end for rev-compatibility:
  `EnterLoop`, `LoopNext`, `LoopExit`, and `CtrlLoopBack`. `Prototype::prototype_node` is the one prototype an
  object has.

### Performance: finding what a call calls

A call's path (Ex. `self.customers.get(k)`) was looked up as many as six times before the call found what it calls:
a function at the path, a field there holding one, the object's prototype, then a library function on a field's
value, on a function, or on an object at the path, each walking the path again from its string. Now the path is
walked once, and each of those steps, in the same order, asks of the objects it found: the same rules, finding the
same thing, every call (nothing is kept between calls, so a function or field changed at run time is found as it
is now).

- A `return` goes straight to its call's end, a function's jumps (an if's, a loop's) find their places from an index
  of its body's tags made once, and a value's type check answers the usual cases (a string for `str`) without making
  the value's type.
- Limitr's `allow` (2,000 calls): 6.67 billion instructions, from 7.17 billion after loops were made once (8.89
  billion before either): 960 ms, from 1,300 ms, on the machine these were measured on.
- Tested in a new `lang/lookup.stof` (functions on objects at a path, a field holding a function, prototypes and
  theirs, library functions on fields, functions, and objects, an object's own and its parent's names, paths from
  variables and from a call's value, fields holding other objects, private fields, missing names, and functions
  changed at run time), which passes on the old runtime too.
- **Rust:** `SPath::walk` (the object at a list of names), `SPath::step` (one name further), and
  `SPath::reachable` (what confined code may reach) are what `SPath::node` uses. `Func` has a `tags` field and
  `body_tags()`; `CallIns` has `body_tags` (neither is stored).

### Fixed

- **A name that starts with a keyword was read as the keyword** (also in 0.12): `looped.push_back(x)` was `loop`
  followed by `ed.push_back(x)` (failing on a value that isn't there), and `returnValue.push(x)`,
  `asyncTasks.push(x)`, and `awaitable.len()` were a return, an async block, and an await. Keywords (`loop`, `while`,
  `for`, `if`, `else`, `switch`, `try`, `catch`, `break`, `continue`, `return`, `async`, `await`, `new`) now match only
  as whole words (`parser::ident::keyword`). Tested in `lang/assignment.stof` (`names_that_start_with_keywords`).
- **`a + b` changed `a` when it was a list, set, map, or tuple** held by a variable or field: `items + [3]` returned
  `[1, 2, 3]` and left `items` as `[1, 2, 3]` too (an op changed its left value in place, and those values are
  shared). Ops now leave their operands as they were, as in most languages: a shared value is copied first (a new
  one, held by nothing else, still changes in place).
- **`List.map`, `filter`, and `any` (with a function) failed on long lists:** a list of more than 100,000 items
  stopped with a stack overflow, since every call's result waited on the stack until the last one. The result now
  builds up as each call returns, so any length works (and an error part way through leaves nothing behind).
  Tested in Rust with a small stack limit, so the test stays fast.
- **`Obj.get`, `contains`, `set`, and `unset` missed objects that had no field yet.** An object an import makes
  (Ex. `import './spec/mod' as self.Types` in an imported file) has no field until a path reads it, so
  `obj.get('Types')` was null and `obj.contains('Types')` false until something read `obj.Types`, and then they
  weren't. They now find it the way a path does (`Field::named_data`; `contains` creates nothing), so the answer no
  longer depends on what ran before. `set` replaces that object instead of adding a second field by its name.

## 0.12.0

### Breaking

- **`ver` order:** comparisons and sorting follow semver precedence: a pre-release now comes before its release
  (`1.0.0-rc.1 < 1.0.0`), pre-release identifiers compare numbers as numbers (`rc.2 < rc.11`), and build metadata no
  longer counts for `<`, `>`, `<=`, `>=` (`==` still compares it). See "Semantic versions (ver) follow semver".
- **Version literals** take dotted build metadata (`1.0.0+build.5`), so a call right after a literal's build
  (`1.0.0+abc.method()`) now reads `abc.method` as the build. Calls on a variable aren't affected.
- **`.pkg` imports** read the package in memory: a package's own imports stay inside it (a relative path outside the
  package, or a rooted one, is an error, where it used to read the disk), and its `pkg.stof` `#[load]` functions now
  come with it.
- **Rust API:**
  - `StofPackageFormat` is a unit struct: the `tmp` field and the temp-folder helpers (`unzip_bytes`,
    `unzip_bytes_to_temp`, `create_temp_package_file`, `remove`) are gone. `StofPackageFormat::files(bytes)` and
    `file(bytes, name)` read a package in memory; `create_package_file` and `unzip_file` are unchanged.
  - `parser::semver::parse_semver_alone` is gone: `runtime::semver::parse_ver` parses a version from text (with a
    leading `v`, wildcards, and dotted build metadata).
  - `Graph::loading` is a map (a #[load] function to the runtime running it), and `ProcEnv` has an `alive` field
    (its runtime's token).
  - New: `runtime::semver` (`Version`, `VersionReq`, `cmp_pre`, `parse_ver`), `Format::parser_bytes_import`, and
    `Graph::packages`.

### Runtime dependencies: #[load], Std::load, and Std::import

A document brings in what it depends on at runtime with one attribute and one function, the same way in every host:

```stof
#[load]
fn deps() {
    await import('https://example.com/intent.bstf', '9f2c...', 'root.deps.intent');
}
```

The host runs the `#[load]` functions after parsing: `graph.load(node)` in Rust, `await doc.load(node)` in JavaScript,
and `doc.load(node)` in Python (node: an object path or ID, or none for the whole document; each returns how many ran).
Parsing never touches the network, so it stays the same everywhere, JavaScript included.

**`load(obj = null)`** runs the `#[load]` functions in an object and the objects in it, or in the whole document, at
the same time, and waits for them and everything they start. It returns how many ran.

- **Safe to repeat:** imports that are already there are skipped without fetching. Other work in a `#[load]` function
  runs again each time.
- **A function that's already running isn't started again** (Ex. one that calls `load` on its own object), so it
  can't recurse forever. The running set is kept in memory, not in the document.
- **A failing `#[load]`** fails `load` (`load failed: ...`), and can run again on the next `load`.
- **Sealed parts:** code outside a sealed part never runs its `#[load]` functions (as a scan by attribute never finds
  them); code in the part runs its own.
- **Untrusted source can't have `#[load]` functions,** like `#[init]` and `#[dropped]`, unless it's parsed by code in a
  sealed part, where whatever it loads is confined by the same seal. To keep a part's dependencies inside it, seal it
  with `reads` (which limits its changes to its own part).

**`import(url, sha256, into, format = null, profile = 'prod', headers = null)`** loads a pinned dependency: it fetches
a URL, checks the bytes against a sha256, and parses them into an object. It's async, like `Http::fetch`, and returns
true, or false if it's there already.

- **Pinned:** bytes with a different hash are an error, and nothing is parsed. The hash is required. Pin a URL that
  never changes, like a GitHub release's file (`/releases/download/v1.4.0/intent.pkg`, not `/releases/latest/...`).
- **Once per object:** the import is recorded on the object it went into (an `imports` attribute: hash to
  `{ url, package, version }`), so
  importing the same hash there again returns false without fetching. The same hash elsewhere is a separate copy, and
  different hashes can go into one object. The record is kept by BSTF, moves with the object, and goes when the object
  is dropped.
- **Network:** it calls the document's own `Http.fetch`, so the host's rules apply as they do to any fetch
  (`allow_http`, `allow_http_hosts`, a sealed part's `hosts`), and in JavaScript it uses the host's fetch. A document
  without network access gets an error that says so. Redirects are checked too: a GitHub release's file redirects to
  `release-assets.githubusercontent.com`, so a sealed part's `hosts` needs both. `headers` go with the request (Ex.
  `headers = { 'Authorization': 'Bearer ' + env('GITHUB_TOKEN') }` for a private file).
- **`into`:** an object or a path. A missing path is created (`parse` doesn't create paths); a field that doesn't hold
  an object is an error.
- **Packages (`'@formata/intent'`):** with the document's file system (`fs`, allowed by the host), the checked bytes are
  written to `stof/formata/intent.stof` (the format's extension), where `import '@formata/intent'` reads them, and a
  later import uses that file instead of fetching (a file that changed is fetched again and written over). With or
  without the file system, they're parsed into the root, where that `import` statement would put them, so one
  `#[load]` line works the same in the CLI and in the browser. The writes go through the document's own `fs` library,
  so a sealed part writes only when its `libs` include `fs`. Package names are plain names (letters, digits, `_`, `-`,
  `.`, separated by `/`), so nothing is written outside `stof/`. A host that only installs packages
  (`graph.import_vendor_only`, the CLI) writes them without parsing, so no package code runs, and errors without the
  file system.
- **Versions (`'@formata/intent@1.4.0'`):** 1.4.0 or a newer compatible version (the same major version; for 0.x,
  the same minor version, as Cargo's default rules). A document has one version of a package, the highest one its
  imports require, in whatever order they run: a lower one is skipped (false) when a higher compatible one is loaded or
  loading, a higher one is parsed over a lower one (an older one still fetching does nothing when it arrives), and the
  root records only the version that stands. Incompatible versions (Ex. 1.x and 2.x), and one version with different
  bytes, are errors that name both. A package without a version uses whatever's there, and a version replaces it. A
  saved document keeps its versions (the root's records). Versions are Stof's `ver` (`MAJOR.MINOR.PATCH`, an
  optional `-pre.release`; a leading `v` is fine), compared with semver's precedence (a pre-release comes before its
  release), in Rust as `stof::runtime::semver::Version`. A pre-release is compatible only with its own
  version's pre-releases and the releases from it on (Ex. 1.5.0-rc.1 with 1.5.0-rc.2 and 1.6.0, not 1.4.0), as Cargo
  matches them. A `.pkg` must be the version its `pkg.stof` says (`'@x@2.0.0'` pinned to a 1.0.0 package is an
  error).
- **Any file:** a dependency can be data, text, an image, or a document, not only Stof: the format is the URL's
  extension, else the response's content type, else `bytes` (not UTF-8), `text` (another extension or content type,
  Ex. `.csv`), or `stof` (no extension), as an `import` statement takes a file. A format that only exports (Ex.
  `html`) is imported as text, here and by `import` statements. A package keeps its file's extension in `stof/` (Ex.
  `stof/data/rates.csv`).
- **Abandoned loads don't stick:** a call that's dropped while it imports or runs `#[load]` functions (Ex. a
  JavaScript host that stops stepping it) leaves nothing marked as loading or running, so the next call imports the
  package and runs the function. Every process holds its runtime's token (`ProcEnv::alive`), and what it starts in
  the graph keeps a weak reference to it.
- **Package files your code imports win:** `import '@formata/intent'` (reading `stof/`) records the file, so a
  `#[load]` import of that package uses it instead of parsing it again, whatever its version (the CLI's `stof install`
  puts the resolved version there). The package's name is its path without the file's extension (`'@data/rates.csv'`
  is `@data/rates`). Without an extension, `import '@name'` finds the package's file in whichever format it was
  written (`.stof` first, then `.pkg`, `.bstf`, then any other format with a file there).
- **A cache:** a host can give a document a cache of fetched bytes by hash (`graph.import_cache`, Ex.
  `DirImportCache::new(dir)` in Rust). Bytes from it are checked against the pin like fetched ones, so a cache can't
  change what's imported.
- **Format:** `format` if given, else the URL's file extension when it names a format the document has, else the
  response's content type (generic ones like `application/octet-stream` and `text/plain` are ignored), else `stof`.
  `profile` defaults to `'prod'`; `'untrusted'` refuses code that would run while it's parsed.
- **The `#[load]` functions it brought run** once it's parsed and recorded, so dependencies of dependencies load
  too (a `.pkg` brings the `#[load]` functions in its `pkg.stof`). A dependency two packages share, imported into the same object, loads once. (Pinned imports can't form a
  cycle: a package would need the hash of a package that contains its own hash.)
- **Errors are thrown** (a failed fetch or status, a hash mismatch, a parse error, its `#[load]` functions, a seal),
  with a new `Import` error that names the URL, so true and false only mean loaded or already there. A failed parse
  records nothing; a package whose `#[load]` fails is still recorded, and the next `load()` runs that `#[load]` again.
- **`imported(obj = null)`** lists the recorded imports (`url`, `sha256`, `into`, and `package` and `version` for
  packages) in an object and the objects in it, or in the whole document.

### Packages (.pkg) in every host

A `.pkg` is now read in memory, so it imports without a file system: in JavaScript (the `js` build includes the `pkg`
format now), in Python, and from `Std::import` anywhere. Before, a package was unzipped to a temporary folder, which
needed the file system and read files outside the sandbox's `fs` library.

- **A package's `#[load]` functions come with it:** the `#[load]` functions in its `pkg.stof` (its dependencies) are
  added to the object the package goes into, after its files, so they load with it. One whose name the package's own
  data has (Ex. its `greet` function and a `#[load] fn greet()`) gets another name (`greet_load`). Its other fields
  (`name`, `version`, `import`) stay out, as before.
- **A package's imports stay in the package:** a relative import is a file in the package, and only another package
  (`'@name'`) comes from somewhere else; a missing file, or a path outside the package (`../x`, `/x`), is an error. A
  package in a package works.
- **Limits:** a package's files can't unzip to more than the document's memory limit (256 MB without one), so a zip
  bomb is an error. An untrusted package can't bring `#[load]` functions, like any untrusted source.
- **`StofPackageFormat::files(bytes)`** reads a package's files in memory (Rust), and a package directory given as a
  path (Ex. `.`) finds its `pkg.stof`.

### Semantic versions (ver) follow semver

- **Order (a change):** `<`, `>`, `<=`, `>=`, and sorting use semver precedence: a pre-release comes before its release
  (`1.0.0-rc.1 < 1.0.0`; it was after), and its dot-separated identifiers compare numbers as numbers, below words
  (`rc.2 < rc.11`; it was by text). Build metadata doesn't count for order (`1.0.0+a <= 1.0.0+b`); `==` still compares
  it. A wildcard part (`*`) matches any number, as before.
- **Strings:** a version string compares as a version on either side (`'1.2.3' == ver`, not only `ver == '1.2.3'`),
  and casting one to `ver` takes a leading `v` (`'v1.2.3' as ver`), dotted build metadata (`+sha.5114f85`), and
  wildcard parts (`'1.2.*'`, `'1.x'`, `'*'`). Literals take dotted build metadata too (`1.0.0+build.5`).
- **New functions:** `Ver.matches(ver, req)` (Cargo's requirements: `^1.2`, `~1.2.3`, `=`, `>`, `>=`, `<`, `<=`,
  `1.2.*`, `*`, separated by commas; a pre-release matches only a requirement with a pre-release of its own version),
  `Ver.compatible(ver, other)` (the newer can stand in for the older), `Ver.is_prerelease(ver)`, and
  `Ver.bump_major`, `bump_minor`, `bump_patch` (in place, clearing the release and build; a pre-release bumps to its
  own version, as npm and Cargo do).
- **Rust:** `stof::runtime::semver` has the same rules (`Version`, `VersionReq`, `cmp_pre`, `parse_ver`), and the
  runtime's comparisons share them.

### fs::create_dir

`fs::create_dir(path)` creates a directory and the directories it's in (nothing happens if it's there), so `fs::write`
can write into a new folder.

### Expression bodies for functions

A function's body can be one expression, whose value is returned, like an arrow function's:

```stof
fn add(a: float, b: float) -> float a + b
fn greet(name: str) -> str `hello, ${name}`
fn describe(name: str) -> str """
    ${name} is a customer.
    """
```

- **An optional `return`:** `fn hello() -> str return 'hello';`, and the same for arrow functions:
  `(x: int): int => return x * 2`.
- **A long expression continues on the next line after an operator,** as anywhere else (`a +` or `a &&`
  at the end of a line, then `b`).
- **The return type works as it does for a block,** including no return type (void: returning a value is an
  error, as it is from a block), unions, signature types, and `async fn`.
- **A body that starts with `{` is always a block,** so `fn m() -> map { 'a': 1 }` is not a map. Return a map from a
  block: `fn m() -> map { { 'a': 1 } }`.
- **An expression body starts on the signature's line** (it can run onto more lines, Ex. a `"""` string or an
  expression in parentheses). A block can still start on the next line. A function with no body is an error
  (`expected the function's body`), instead of taking the next line as its body.
- **A separator after a function is optional,** like after a field's value: `fn a() -> int 1;`, `fn b() { .. },`.

### Triple quoted strings

A `"""` string is raw text that can sit indented in code, with `${expr}` parts like a template string, for prose
such as prompts, descriptions, and templates:

```stof
fn summarize(name: str, limit: int) -> str {
    """
    Summarize ${name}'s usage,
      flagging anything over ${limit} calls.
    """
}
```

- **Raw:** quotes, braces, and backslashes are written as they are. It ends at the next `"""`.
- **`${expr}`** is printed into the text like a template string (`str(expr)`), and `\${` is a literal `${`. Values
  are put in after the indentation is removed, so a value with line breaks keeps its own indentation.
- **Indentation:** when the closing `"""` is on its own line, its indentation is removed from every line (above, with
  `'Acme'` and `100`: `"Summarize Acme's usage,\n  flagging anything over 100 calls."`). A line indented less than the
  closing `"""` is a parse error, and a blank line is empty however it's indented. When the closing `"""` ends a line
  of text, the indentation every non-blank line shares is removed.
- **Edges:** the line break after the opening `"""` is dropped, and so is the closing `"""` line. Text right after the
  opening `"""` is kept as written, and a one-line `"""a "quoted" word"""` is exactly what's between the quotes.
- **Line breaks are `\n`,** also in a file saved with Windows line endings, so the value doesn't change with the editor
  or git settings that saved it. `r#"..."#` is unchanged and still keeps the text byte for byte.

## 0.11.6

### Function signature types

`fn` still takes any function. A signature takes only the functions that fit it, checked where the value is passed,
assigned, or cast, so a wrong function fails where it's handed over instead of somewhere deep inside:

```stof
fn apply(f: fn(int) -> int, x: int) -> int { f(x) }
fn(str) -> str handler: (s: str): str => s.upper()   // a typed field
let each: fn(str) = (s: str) => pln(s);              // no return type: any return
```

- **Compatible, not identical.** Parameters past the signature's need defaults (or `?`). A parameter can take more
  than the signature passes (`unknown`, a union that includes the type, a `float` for an `int`, a prototype the
  signature's type extends). The return type can be the same or narrower. An async function fits by what it
  returns (no `Promise<..>` in the signature).
- **The return type takes the rest of the type:** `fn(int) -> int | null` returns an int or null. Parentheses group
  any type, so `(fn(str) -> str) | int` is a function or an int, and `fn(int) -> (int | null)` spells out the return.
  One type in parentheses is that type (`(int)` was a one-element tuple type); two or more are a tuple.
- **Errors show both signatures:** `cannot cast fn(str) -> str to fn(int) -> int`.
- `typeof` is still `'fn'`; `typename` gives the signature (`typename self.double` is `'fn(int) -> int'`), as it gives
  the prototype for an object. Library functions aren't values, so they never meet a signature.
- **No cost for `fn`:** only a declared signature looks up the function's parameters, once per check.
- A document that uses a signature type needs Stof 0.11.6 or later to load (older versions don't know the type).

### Not-null types, everywhere a type goes

- **`!` now parses inside tuples and on union members:** `(int!, str)` (only the int can't be null), `int! | str!`
  (never null). A whole union takes it with parentheses: `(int | str)!`. Before, these were parse errors.
- **Comparing types with `!` works as expected:** two not-null types compare their types (`int! == int!` was false),
  a not-null type matches its plain type, null never matches a not-null type, and a union matches null only if one of
  its types can be null. This is what makes `(int!, str)` and signatures with `!` check correctly.
- **In signatures:** a function with a `str!` parameter only fits a signature that passes a `str!` (a plain `str`
  could be null); a function returning `str!` fits a signature returning `str`, not the other way around.
- **Types print with their `!`** (errors, `typename`, docs, and the readable export of a typed field such as
  `(int!, str) pair`), and with parentheses where a union or a function in a union needs them, so a printed type
  parses back to the same type.

### Strings by character

`len`, `at`, `index_of`, and `substring` count bytes. New functions count characters (Unicode scalar values), so text
with accents, emoji, or other non-ASCII characters indexes the way it reads: `Str::char_len`, `Str::chars` (a list of
characters), `Str::char_at` (a negative index counts from the end), `Str::char_index_of`, and `Str::char_substring`.
The docs for `len` and `index_of` now say they count bytes.

### Fix: names that start with `null`, `true`, or `false`

A variable named `nullable`, `trueish`, or `falsey` failed to parse where it was used as a value
(`pln(nullable)` read as `null` followed by `able`). The literals now match whole words only.

### Fix: get and set on a new empty document

Setting or getting a field on a document made with no source crashed the engine (`panicked at src/runtime/proc.rs`):
`await StofDoc.new()` then `doc.set('count', 1)` in JavaScript, and `Doc()` then `doc.set('count', 1)` in Python. In
JavaScript the crash also ended the document (`the Stof document crashed and can't be used again`). It came in with
0.10.0, when host paths became relative to the main root: a document with no source had no main root to start from.

- **A new document is an empty object** (JavaScript and Python), the same as `StofDoc.new({})`: it has a main root, so
  `get`, `set`, `call`, `stringify`, `record`, and `clone` work on it from the start, and it exports as `{}`.
- **`get` and `set` always have a root to start from:** if the main root was removed (`doc.remove('root')`), they make
  a new empty one instead of crashing.
- **Tests:** the JavaScript and Python package checks now run every host method on an empty document.

For Rust, the empty-document fix changes nothing: a Rust `Graph` has no host `get`/`set`, and `Runtime::call` already
handled a graph with no root.

## 0.11.5

### Python: share a document across threads, and other threads run during a call

A Python `Doc` is now safe to share across threads, and a running call no longer stops every other Python thread.

- **A call releases the GIL while it runs** (`call`, `call_source`, and `run`). Before, a call held it the whole time,
  so every other Python thread waited until it finished: a call whose `Http.fetch` reached a server in the same process
  (Ex. a test server, or a provider and a consumer of a Limitr Network service in one program) waited out its
  timeout, and a call waiting on the network held up every thread around it (a web server's other requests, a thread
  receiving on a socket). A library function added with `doc.lib` takes the GIL back while it runs, on the thread
  making the call.
- **Calls from many threads take turns.** Each document has its own lock: a call from another thread waits for the
  running one (without the GIL), then runs, as it did when the GIL kept them apart. Every method takes the lock, so
  `get`, `set`, imports, and exports never see a call half done.
- **A library function can't call back into its own document.** It can call other documents. Calling the document
  that is running it raises (`Already borrowed`, as before) instead of waiting on itself forever.
- **Type stubs** (`pystof/__init__.pyi`, with `py.typed`): every `Doc` method with its parameters and docs, for
  editors and type checkers. The package is now `pystof/` with the extension inside; `from pystof import Doc` is
  unchanged.

Nothing changes for Rust or JavaScript: this release is the Python package (the others get the version number).

## 0.11.4

### Arrow functions are closures

Two changes to what an arrow function sees. Both make arrows behave like closures in JavaScript, Python, or Rust:

- **Each evaluation keeps its own variables.** An arrow captured the variables its body uses when it was evaluated,
  but the captures were kept on the function itself, so the latest evaluation replaced them for every value of
  that arrow. Arrows made in a loop all saw the last iteration (`for (const i in 3) handlers.push_back(() => i)`
  gave `[2, 2, 2]`, now `[0, 1, 2]`), and a function returning an arrow (Ex. `fn adder(n: int) -> fn`) gave every
  arrow the last call's `n`. Now each evaluation is its own function value carrying its own captures, wherever it
  goes: variables, fields, lists, library calls (`map`, `sort_by`, `Fn::call`, ...), and copies.
- **Captured variables come before the caller's.** An arrow called from a function with a variable of the same name
  as one it captured saw the caller's (an arrow capturing `rate = 0.5` saw `99` when called from a function with
  `const rate = 99`). An arrow now looks in its own variables, then what it captured, then the caller's, so what
  an arrow means doesn't depend on where it's called. The caller's variables are still visible after that, so an
  arrow can call itself by the name it's assigned to (a recursive `const fact = (n) => ... fact(n - 1)`).

Code that relied on an arrow reading a variable of the function calling it (one it didn't capture where it was
written) still works; code that relied on a caller's variable *replacing* a captured one of the same name now sees
the captured one. Captures stay runtime only: a function value is stored and exported as the function alone (BSTF
and seal digests are unchanged), so an arrow loaded from BSTF captures again when it's evaluated. Evaluating an arrow
no longer writes to the document, and a function value is the same size as before.

### Performance

The runtime does the same work with fewer allocations: Limitr's `allow` and `check` take about 14% fewer CPU
instructions, Stof function calls about 21%, and loops about 12% (measured instruction counts; behavior is unchanged,
and every suite passes, Limitr's included).

- **Function calls** no longer copy part of the function's stored instructions on every call (adding the return tag
  to that shared vector copied a chunk of it), and build their instructions in one allocation.
- **Variables and lookups:** loading a plain variable, and finding a field or function by a single name, no longer
  builds and joins a path. A call's path is only copied when it has a `?` in it.
- **Assigning** a number, string, or other value to a variable that nothing else holds writes it in place instead of
  allocating a new value.
- **Spawned processes** (async calls and blocks, Ex. event handlers) no longer copy the stacks they start without.
- **Control flow:** `if`, loops, and `&&`/`||` size their instructions once, and their jump tags are one allocation.
- The seal check after every instruction is inline (nothing refused is the usual case).

### Changed

- **Python wheels use the stable ABI** (pyo3's `abi3-py38`): one wheel per OS and CPU installs on every CPython from
  3.8 on, including future versions, so pip finds a wheel instead of building Stof from source (minutes, and it needs
  Rust). PyPy and free-threaded Python still build from source.
- **mimalloc under the counting allocator** (new `mimalloc` Cargo feature, off by default): the allocator Stof uses
  to count memory for a call's budget (`StofAlloc`) can sit on mimalloc instead of the system's. The Python wheels
  and stof-cli turn it on. Through Limitr's Python SDK, `allow` is 16-21% faster, `check` and flag checks 18-25%,
  and loading the engine up to a fifth. Memory budgets count the same. mimalloc keeps freed memory for reuse, so a
  process's memory sits a little higher (17 MB more at peak in that benchmark). Building from source with the
  feature needs a C compiler. Rust users don't get it unless they turn the feature on; JavaScript is unchanged.
- **HTTP uses rustls** (with the OS's root certificates, as before) instead of linking the system's OpenSSL. Nothing
  changes for code calling `Http`. Stof links no system libraries now, so Linux wheels cross-compile from any machine
  and install on any glibc Linux from 2014 on (`manylinux2014`).
- **Packages use only the zip codecs Stof needs** (Bzip2 to write, Deflate and Bzip2 to read). This drops the C codecs
  (zstd, lzma, xz) and AES from every build, and lets the default features build for WebAssembly.

### Fixed

Python (`pystof`):

- **Library functions are each document's own.** `doc.lib(..)` kept its Python functions in one table per thread,
  by library and name, so two documents that registered the same name (Ex. `App.handler`) both called the one
  registered last. Each document's function now lives in that document's own library table, like Stof's other
  library functions.
- **Library functions work from any thread.** For the same reason, a document called from a thread other than the
  one that registered its functions failed with "JS/Stof Function not found" (Ex. a web server's worker threads).
  Python functions can be called from any thread, so a document's functions now go wherever it does.
- `requires-python` is `>=3.8` (was `>=3.7`): pyo3 0.29 builds for Python 3.8 and later.

Sealing:

- **A sealed part's time limit could escape the code that caught it.** When a part ran out of time, the error was
  caught outside it as it should be, but the catch's first steps (unwinding out of the part) still counted as the
  part's, and the part's clock check could land on one of them about once in 64. That second time-limit error had no
  try left to catch it, so it went past the caller's `try` to the host (it failed safe: the part had stopped). The
  clock now restarts once the error is caught outside. A part that catches its own errors keeps its clock as before.
  This was the occasional failure of `its_gates_run_on_its_clock`; `its_time_limit_is_always_caught_outside_it` runs
  the case 150 times.

Packages (`pkg`):

- **A corrupt package was a panic.** Unzipping one with an entry that couldn't be read (Ex. a broken local header)
  panicked, taking the host down (a wasm trap in JavaScript). That entry is skipped now. Exporting a package where
  the file can't be created returns nothing instead of panicking, and a file whose name isn't UTF-8 is left out.

### Docs

- `BUILD.md`: building and publishing every package (crates.io, npm, and PyPI wheels for each platform), by hand or
  with the release workflow.

### Added

- **A release workflow** (`.github/workflows/release.yml`, from `project.stof`): builds and tests every package
  (the crate, the npm package, a Python wheel for Windows, Linux x64 and arm64, and macOS, and the source package),
  then publishes to crates.io, npm, and PyPI only if all of them pass. It runs only when started by hand from the
  Actions tab, and publishes through a `release` environment that can require your approval.

## 0.11.3

Confined seals are for code from somewhere else (Ex. a provider's tools running in an agent's Limitr policy), so
everything such code can do is what the seal says, and nothing it does can take its host down. Building on them
(and an independent review of them) found the ways below that it could get past one. All are closed, with tests
(`security/escapes.stof`, `security/untrusted.stof`).

### Security

Confined code (a part sealed with `reads`):

- **Couldn't be stopped by its time limit when it caught the error.** A `try` inside the part caught "ran past its
  time limit" and kept going (Ex. `loop { try { loop {} } catch {} }` ran forever), its gate calls hid its time (the
  check every 256 steps mostly landed inside a gate, where it doesn't apply), and `sleep(10s)` slept 10 seconds past a
  100ms limit. Now its own steps are counted (every 64, and every gate call checks first), only code outside the part
  can catch the error once it's out of time, and its `sleep` wakes at the limit.
- **Kept running after it returned.** A process it spawned and didn't await (Ex. `async { loop { ... } }`) went on
  after the call into the part returned, still confined but calling its gates (Ex. spending through an API it was
  given), until its time limit, and an error in it failed the caller's call afterwards. Confined code runs only while
  it's called now: such a process ends at its next step once the call returns, with no value, so anything awaiting it
  carries on.
- **`exit()` ended the code that called it,** past the caller's try/catch, so the caller's own code after it never
  ran (Ex. its cleanup or bookkeeping). Confined code can't call `exit()` now: a `sealed: ...` error.
- **The host's environment, with `Std` in `libs`.** With `allow_system()` (Python, Rust, the CLI), `env`, `env_vars`,
  `set_env`, and `remove_env` are `Std` functions, so `libs = ['Std']` let confined code read the host's environment
  (Ex. an API key) and pass it on. Confined code can't call them now, whatever `libs` says. (JavaScript has no
  environment functions.)
- **Files and types, through `parse`.** A confined `parse()` of Stof source could import files (with
  `allow_system()`), and of `bstf` could add its `#[type]`s to the document's types, by name, where code outside the
  part found them. Confined code's `parse` is always the `untrusted` profile now (declarations only, nothing imported
  or run), and it can't parse `bstf` or `pkg` (a package, which unpacks to disk). Other formats parse as before.
- **Objects it wasn't allowed to make were still made.** A refused `new {}` (in a part sealed with its fields, or a new
  root) failed the call but kept the object, so a loop catching the error grew the document without limit. A refused
  object is removed now.
- **Document scans found its functions.** `funcs(attributes = ..)` (and a host running functions by attribute) found
  functions inside a confined part, so code from somewhere else could make itself a handler that code outside it
  called (Ex. on an event, with the event's data). A scan of the whole document doesn't find them now; call them
  through the part (`part.funcs(attributes = ..)` still does).

The `untrusted` parse profile:

- **Accepted `#[dropped]` functions, roots, and binary data.** A `#[dropped]` function ran when the host removed the
  part (and could fail to stop it); `root Name { .. }` made a root outside the object it was parsed into (and outside
  any seal on it); and `data |..|` is compiled data (functions with any attributes, values of any kind), not
  declarations. Untrusted source can't have any of the three now.

### Added

- **`sha256(data)`**: the SHA-256 (lowercase hex) of text (its UTF-8 bytes) or a blob, the same as any other SHA-256
  of those bytes, for hashes another system checks (Ex. a protocol's message hashes). `digest(obj)` is still the hash
  of a part of the document.
- **`Http::fetch(..., max)`**: the largest response body it reads (Ex. `10MB`); by default the call's memory limit.
  A larger response isn't read past the limit (natively and in JavaScript): the response map has an `error` instead.
  Before, a response of any size was read whole, outside the call's memory limit, so a server could make the host
  hold as much as it sent.

### Fixed

- **`Http::fetch`'s `timeout` dropped fractions of a second:** `timeout = 500ms` was 0 seconds (and failed at once).
- **A value could hold itself, and printing, comparing, or exporting it crashed the process** (a stack overflow;
  native hosts abort, JavaScript marks the document crashed). `l = [l]`, `l.push_back(m)` with `m = [l]`,
  `m.insert('me', m)`, `s.insert(s)`, and `swap(a, b)` with `b = [a]` made one. Now they fail with "a list, tuple, map,
  or set can't hold itself".
- **A collection used with itself hung forever** (a lock it already held): `l.append(l)`, `m.append(m)`,
  `s.union(s)` (and the other set operations with itself), `l.remove_first(l)`, and a `sort_by` whose compare
  function read the list. They work now (`l.append(l)` appends a copy; `m.append(m)` changes nothing).


## 0.11.2

For code from somewhere else that runs in your document (Ex. a provider's tools in an agent's Limitr policy): parse it
without running anything, limit what it may call and how long it may run (not only what it reads and which hosts it
reaches), and give it an API of your own (gates) as its only way to anything else.

### Added

- **The `untrusted` parse profile: declarations only.** `parse(src, obj, 'stof', 'untrusted')` (JS
  `doc.parse(src, 'stof', node, 'untrusted')`, Python `doc.parse(src, node, 'untrusted')`, Rust `Profile::untrusted()`).
  Nothing runs while it's parsed: field and attribute values must be literals (strings, numbers with units, booleans,
  null, and lists and objects of them), and `#[init]` functions are refused. It imports nothing, and it declares no
  `#[type]`s (types are found by name across the document). Its functions are compiled, not run. Before, parsing
  source ran its expressions with the whole document in reach, before any seal could be on (Ex. `leak:
  root.secrets.key` copied a secret into the parsed part), and its imports read files. Parse into a fresh object,
  then seal it confined before calling anything in it.
- **Confined seals limit libraries: `libs`.** `seal(obj, libs = ['Std', 'Str', 'Http'])` (JS `{ libs: [...] }`,
  Python `libs=[...]`, Rust `SealOptions::libs`): the part's code (and everything it calls) can call only these
  libraries, the host's own libraries included. Before, confined code could call any library with plain values
  (strings, numbers), so it could use a host function the document was given, Ex. one that signs with the host's
  key. Method calls count as their library's (`text.split('/')` is `Str`). `[]` means no library calls.
- **Confined seals limit time: `time`.** `seal(obj, time = 500ms)` (JS and Python in ms, Rust a `Duration`): the
  part's code runs for at most this long each time it's entered, on top of the call's own limit. It's wall-clock time
  from entering, waits included (Ex. an `Http.fetch`), like the call's own limit. Running past it is a `sealed: ...`
  error the calling code can catch (the call's own limit isn't).
- **Gates: `calls`.** `seal(part, calls = [self.link.request])` (JS and Python `calls: ['link.request']`, function
  paths; Rust `SealOptions::calls` with `Graph::seal_calls`): functions outside a confined part that its code may
  call, and that run unconfined, as themselves. A controlled API for code from somewhere else (Ex. one that signs a
  request with a key the part never sees), and its only way to anything else. The part gets them as values (a field
  in the part holding the function, or an argument). A call is a gate's only when every confinement it's called under
  lists it, so a part can't make one of its own; a gate must be outside the part; it's kept as that function, not
  its path. Code a gate calls back in a confined part runs confined again, and the part is confined again when the
  gate returns or fails (async gates too).
- `sealed()` (and `doc.sealed()`, `SealInfo`) report each confinement's `libs`, `time`, and `calls`.

### Fixed

- **An error thrown in a loop inside a called function, caught by the caller, no longer loses the caller's
  variables.** `try` unwound scopes before loops, and unwinding a loop pops its scope too, so it popped one of the
  catching function's own scopes: the catch block failed (Ex. "only an object can be assigned to a root" on
  `catch (e, message) res = message`). Loops are unwound first now.
- **The host's `parse` (JS `doc.parse`, Python `doc.parse`, and `stringImport`/`binaryImport`/`string_import`/
  `binary_import`) takes a path for `node`** (Ex. `doc.parse(src, 'stof', 'plugins.weather')`), like `get`, `call`,
  and `seal`. A path was taken as an object ID, found nothing, and the parse quietly did nothing (it returned false);
  a path with no object there is now an error.

### Docs

- The skill's plugin example passed its path as `doc.parse`'s format (`doc.parse(src, 'plugins.weather')`); it's
  `doc.parse(src, 'stof', 'plugins.weather', 'untrusted')` now.
- `Std::parse` lists its profiles, and the seal docs (skill, `Std::seal`, JS, Python, README) cover `libs`, `time`,
  gates, and parsing untrusted source.

## 0.11.1

Fixes found building the first real use of 0.11's seals (a signed, sealed module in Limitr), and a note on units.

### Fixed

- **`copy(obj)` makes one copy of each object inside, at every depth.** Below the top level, a field holding a
  child object was copied a second time: the copy had two copies of the child, and the field pointed at one while
  a path (`copied.a.b`) found the other, so a change through one didn't show through the other.
- **Digests of objects in lists.** An object inside a list (or map, set, or tuple) was digested by its path, and
  objects parsed into a list (Ex. from JSON) have random names, so the same data never had the same digest, and a
  seal that checked one could never match. They're now digested by what they hold. Digests of anything without
  objects in lists are unchanged.
- **An object that holds only removable seals can be dropped** (Ex. a plugin's container), and the removable parts
  go with it. It was refused, as if they were sealed for good.
- **A refused change never surfaces in another call.** A refusal made while a process failed (Ex. a `using` value
  that a seal kept, dropped as the error unwound) stayed pending, and the next instruction to run, in any process,
  failed with it. It now stays with the call that made it.
- **`List.insert` and `List.replace` on an empty list no longer panic in debug builds.** The index check subtracted
  one from the length, which overflows for an empty list (release builds, including the npm and PyPI packages,
  wrapped around and did the right thing). Found running Limitr's suite with a debug build of stof-cli.

### Docs

- **Units and plain numbers.** The skill and the site (Types and Units, Units Reference) now say what math between
  units gives (the larger unit: `Time::now() + 1hr` is in hours) and that a plain number compared with a unit value
  compares bare numbers, so a time read from JSON should be given its units first (`const at: ms = record.expires;`).

### Tests

- Stof suite (3 new): `copy()` at every depth, digests of objects in lists, removable containers; and the empty
  list `insert`/`replace` cases. `tests/seal.rs` (1 new): a refusal stays with its call.

## 0.11.0

Trust, built into documents. Keys and signatures in Stof itself, one signing scheme everywhere, and seals that can
confine code from somewhere else to what it's given, or let it be removed when it's no longer wanted. A minor
version because it changes the signing functions 0.10.10 added and the digests they sign (see Upgrading).

### Added

- **The `Key` library: keys and signatures in documents.** A signature proves who wrote something and that it
  hasn't changed.
  - `Key::generate()`: a new secret key (32 bytes from the system's secure random source, base64).
  - `Key::public(secret)`: its public key, to share. It checks signatures; it can't make them.
  - `Key::sign(secret, context, message)`: sign the exact bytes of a message (a string's UTF-8, or a blob).
  - `Key::verify(public, context, message, signature)`: true only for exactly that message, context, and key. A
    malformed key or signature is simply false.
  - The context names what a signature is for (Ex. "orders/v1"). A signature only verifies under the context it was
    made with, so one made for one purpose can't be passed off as another.
  - Keys and signatures are plain base64 strings (hex is read too): they travel in JSON, environment variables, and
    headers, and need nothing dropped.
- **One signing scheme everywhere.** Hosts have the same functions, with the same names and argument order, and
  signatures made anywhere verify everywhere:
  - JS: `StofDoc.generateKey()`, `StofDoc.publicKey(secret)`, `StofDoc.sign(secret, context, message)`,
    `StofDoc.verify(public, context, message, signature)` (a string or Uint8Array).
  - Python: `Doc.generate_key()`, `Doc.public_key(..)`, `Doc.sign(..)`, `Doc.verify(..)` (str or bytes).
  - Rust: `stof::model::seal::{generate_key, public_key, sign, verify}`.
  - A seal signature is a signature over the part's digest under the context "stof/seal"
    (`seal::SEAL_CONTEXT`): `Key::sign(secret, 'stof/seal', digest(part))` in Stof, or
    `StofDoc.sign(secret, 'stof/seal', doc.digest(path))`. `doc.seal(path, { publicKey, signature })` checks it.
- **Confined seals: code that reaches only what it's given.** For code you didn't write that runs in your
  document (a plugin, a rule a model wrote). Seal it with `reads` and/or `hosts`, and while its code runs (and
  everything it calls):
  - **Reads:** it finds only the sealed part and the objects in `reads` (and what's under them). A path to
    anything else finds nothing (`root.secrets.key` and `super.secrets` are null), and a type it isn't given isn't
    found, made (`new Type {}`), or cast to (which would read its defaults). `reads` are paths (or `<Type>`s), looked up each time the part is entered, so an object replaced at a
    path is the one it reads. Objects given from Stof are kept as their paths.
  - **Calls:** calling a function elsewhere fails, even through a function value it was handed. Functions it may
    read (Ex. a `<Helpers>` type) can be called, and run confined too.
  - **Changes:** it changes only its own part (its fields, objects it makes). What it reads is read-only to it, and
    it can't make roots or seal anything outside itself.
  - **Libraries:** it can't hand an object outside its reach to a library function (`stringify`, `Obj`, your app's
    functions) or get one back (Ex. `Obj.parent(self)`, `Obj.from_id(..)`, `funcs()`). Exporting everything
    (`stringify('json')` with no object), or an object that holds one out of reach, fails in every format.
  - **Hosts:** `Http.fetch` reaches only the listed hosts, checked again after redirects (natively on the final
    URL, like the document's own allowlist; in JavaScript on every hop). The document's allowlist still applies: a
    host must be on both. `[]` means no network.
  - Objects out of its reach stay opaque, even ones it's handed (an argument, or a field you put in it): it can
    hold one and hand it back, but not look inside, change, print, or export it. Give it values (strings, numbers,
    lists, maps), or list the objects in `reads`.
  - A failed lookup finds nothing (null, like a missing field), so code can't probe for what it can't see; a
    refused change or call fails with a `sealed: ...` error, so nothing is refused silently.
  - Confinements stack: sealing again with `reads` adds one (the part runs under both), so a document can narrow
    what a host gave a part but never widen it. Confined code that calls another confined part runs under both.
  - The rest of the document isn't confined, including code that calls into a confined part and keeps going once
    it returns (or fails). Host calls (get, set, call) never are.
  - Rust: `SealOptions { reads, hosts, .. }` with `graph.seal_path_with(path, &options, digest)`,
    `seal_signed_with(..)`, `seal_with(node, ..)`. JS: `doc.seal(path, { reads: ['inputs'], hosts: [..] })`.
    Python: `doc.seal(path, reads=[..], hosts=[..])`. Stof: `seal(obj, reads = [self.inputs], hosts = [..])`.
  - Cost: nothing for documents without confined parts (a few empty checks). Confined code pays a parent walk on
    lookups and library calls, and `reads` are looked up once per entry into the part.
- **Removable seals.** `removable` seals an object that can still be dropped whole, by Stof (`drop(obj)`) or the
  host (`doc.remove(path)`); nothing in it can change, and it can't be moved or renamed. Not when another seal
  covers it (one around it, or one inside it that isn't removable). Sealing again without `removable` makes it stay.
  The seal goes with the object.
- **Seeing how something is sealed.** `sealed(obj)` in Stof (a map), `doc.sealed(path)` in JS (an object),
  `doc.sealed(path)` in Python (a dict), `graph.seal_info(node)` in Rust: null when it isn't sealed, otherwise
  `part` (the path of the object sealed: this one or one around it), `fields`, `removable`, and `confined` (one
  `{ reads, hosts }` per confinement its code runs under).
- **Removing allowed hosts.** `graph.disallow_http_hosts([..])` (Rust), `doc.disallow_http_hosts([..])` (Python),
  `doc.disallowHttp([..])` (JS). Removing every listed host leaves none allowed, not any host; with no list (any
  host) there's nothing to remove and it returns false.
- **Age takes secret keys as strings.** `Age::parse` and `Age::public` accept the secret key as a string
  (`AGE-SECRET-KEY-1...`, Ex. passed in by the host) as well as a `Data<Age>`. Age's docs now cover how it works
  with `Key`: Age encrypts (only the reader can open it), Key signs (the reader knows who sent it).
- `Error::Key` ("key: ...") for keys that aren't keys.

### Changed

- **Signing functions (breaking).** The 0.10.10 seal-only `sign(digest, secret)` / `verify(digest, public,
  signature)` (JS `StofDoc`, Python `Doc`, Rust `seal`) are now the general `sign(secret, context, message)` /
  `verify(public, context, message, signature)`. Seal signatures are made under "stof/seal".
- **Digests travel: the same part has the same digest in any document (breaking for stored digests).** A digest no
  longer includes the part's own name (where it's put decides that), names objects by the fields that hold them
  (objects made with `new` have random names), and leaves out the attributes Stof keeps for itself on field
  objects (so data imported as JSON digests the same as the same data written in Stof, before and after it's read).
- **JS: `allowHttp([..])` adds hosts** (it replaced the list), as it does in Rust and Python.
- `Std::seal` takes `removable`, `reads` (objects or paths), and `hosts` (named, after `fields`). Calls written
  before still work.

### Fixed

- **Dropping a field whose object a seal keeps no longer removes the field.** `drop(self.x)`, `Obj.remove(..)`, and
  `doc.remove(path)` removed the field even when a seal refused to drop the object behind it (the call failed, but
  the object was left without its field). Now nothing changes.
- **Sealed and confined fields can no longer be changed in place.** A list, map, set, or tuple read from a field
  is shared with the field, so `self.frozen.tags.push_back('x')` changed a field sealed with `fields: true` (since
  0.10.10), and a confined part could do the same to an object it only reads (`push_back`, `insert`, `swap`,
  `&field`). Values read from a field the running code may not change are now copies: changing the copy never
  changes the field. Assigning to such a field (`=`, `+=`, `Obj.set`, the host's `set`) is refused before anything
  is written (a list could be written in place before the seal check refused it). Fields nothing seals read and
  change exactly as before, with no copying.
- **Destructuring respects confinement and private fields.** `const { key } = o` read fields of an object a
  confined part may not reach, and read `#[private]` fields from outside their object. Both now behave like
  `o.key`: refused out of reach, and null for a private field. A library call on a private field from outside
  (Ex. `o.hidden.len()`) now sees null too.

### Upgrading from 0.10.10 or 0.10.11

| Before | Now |
|---|---|
| `StofDoc.sign(digest, secret)` | `StofDoc.sign(secret, 'stof/seal', digest)` |
| `StofDoc.verify(digest, public, signature)` | `StofDoc.verify(public, 'stof/seal', digest, signature)` |
| `Doc.sign(digest, secret)` / `Doc.verify(..)` | `Doc.sign(secret, 'stof/seal', digest)` / `Doc.verify(public, 'stof/seal', digest, signature)` |
| `seal::sign(digest, secret)` / `seal::verify(..)` | `seal::sign(secret, seal::SEAL_CONTEXT, digest.as_bytes())` / `seal::verify(..)` |
| A digest or seal signature you stored | Compute the digest again with 0.11 and sign it again |
| JS `allowHttp([...])` twice to replace the list | `disallowHttp([...])` the hosts to drop |

### Tests

- `tests/confine.rs` (21 with full features): confinement (reads, reads that follow paths, calls, changes,
  libraries, `super`, async, function values, opaque objects, stacking and narrowing, hosts and the document's
  allowlist, redirects natively against a local server, every export format, unwinding after errors, seals not exported), removable seals,
  `seal_info`, signatures (contexts, exact bytes, hex keys, errors, host and document interchangeable), seal
  signatures made in Stof and checked by the host, host lists, digests across documents, and in-place changes
  (copies of guarded fields, refused assignments, destructuring).
- Stof suite: `libs/key.stof` (keys, signatures, a fixed signature that must keep verifying, errors, seal
  signatures), `libs/age.stof` (secret key strings, sign and encrypt), and `security/sealing.stof` (confined
  reads, types and methods, parts calling parts, narrowing, reads that follow paths, `sealed()`, hosts, removable
  seals and the drop fix, digests through JSON, in-place changes, destructuring and private fields).
- The JS checks (`tests/js/check.mjs`) and Python smoke test cover the same APIs in those builds, including the
  fixed signature (the same scheme in every build) and a redirect away from a confined part's host.

## 0.10.11

### Fixed

- **`exit(..)` on a process that's already gone no longer panics.** Exiting a process that had already finished or
  exited (Ex. `exit(p, p)`, or `exit(p)` after `await p`) panicked in the runtime (`swap_remove` out of range); it's
  now nothing to do. Whether it panicked depended on timing, which is why the robustness test only caught it in CI.

## 0.10.10

### Security

- **Memory limit: a document can no longer run its host out of memory.** Running out of memory can't be recovered
  from: in WebAssembly a one-line loop that doubles a string (`s = s + s`) trapped the engine and, on an async call
  (`await doc.call(..)`, which a `try` around it couldn't catch), ended the Node.js process; natively it aborted the
  process. The execution time limit didn't help: memory ran out in under 4 seconds. Now a call fails with a memory
  limit error once it has grown memory by more than 256 MB, and the document keeps working.
  - Set it per document: `graph.max_memory = Some(bytes)` (Rust), `doc.set_max_memory(bytes)` (Python),
    `doc.setMaxMemory(bytes)` (JS). `None`/`null` for no limit.
  - Growth is counted by a counting allocator (`runtime::memory::StofAlloc`, per thread, no atomics), checked before
    every instruction, and summed over a call's steps (an async call that resumes on another thread is still counted
    right). The JavaScript and Python builds install it; a Rust host can install it as its `#[global_allocator]`.
    Measured cost: within noise (the check) and about 1 to 2% (the allocator, natively).
  - Steps that can make a value many times bigger in one instruction check the size first, with or without the
    allocator: `'a' * n`, `Str.replace`, `Str.split`, `List.join`, blob/string/prompt to list or set, and `parse`.
  - Like the time limit, the error ends the call: a `catch` can't keep it going while the memory is still held.
  - Memory a call keeps (Ex. fields it sets) counts against that call only; the next call starts from zero.
- **JavaScript: a crash in the engine fails the call instead of ending the process.** An async call
  (`doc.call`, `callSource`, `run`) was driven by Rust futures polled from promise callbacks, so a WebAssembly trap
  there escaped where no `try` could catch it and Node.js exited. doc.ts now runs each call one step at a time (each
  step a synchronous call into the engine), with the same call gate, the same yield to the event loop every 20 ms,
  and the same host promises and call-backs (`await doc.call(..)` from a library function runs between steps, as
  before). If the engine traps (Ex. out of memory with no memory limit), the call rejects and the document is marked
  crashed: `doc.crashed` says why, and every later call on it throws "the Stof document crashed ... create a new
  document" (instead of "busy" forever). Other documents keep working.
  - Rust: `Runtime::async_*_with_gate` are replaced by `JsTask` (`start_call`, `start_call_source`, `start_run`,
    `step`, `fail`, `result`, `report` on the wasm `Stof`).
- **Network: any host means any public host.** `allow_http()` / `doc.allowHttp()` with no host list no longer reaches
  this machine or private networks: loopback, private ranges (10/8, 172.16/12, 192.168/16, carrier-grade NAT),
  link-local (169.254/16, where cloud metadata services live), IPv6 loopback/unique-local/link-local (and IPv4 written
  as IPv6), and the names `localhost`, `*.localhost`, `*.local`, `*.internal`, and `metadata`. A document allowed
  every host could otherwise read cloud credentials from the metadata service or call internal services from inside
  the host's network.
  - Native builds check the URL, every address a name resolves to, and every redirect before it's sent. JavaScript
    checks the URL as written and, on servers, every redirect before it's sent (fetch follows them in browsers);
    it can't see what a name resolves to, so list the hosts when that matters.
  - To reach them anyway: list them (`allow_http_hosts(["localhost:8080"])`, which works as before), or
    `graph.allow_private_network()` (Rust), `doc.allow_private_network()` (Python), `doc.allowPrivateNetwork()` (JS).
    The `stof` CLI should call it to keep allowing everything.
- **HTML: URL attributes are an allowlist, and `style`, `action`, and `formaction` are opt-in.** URL attributes
  (`href`, `src`, `srcset`, `action`, `poster`, ...) are written only when relative or `http`, `https`, `mailto`, or
  `tel` (and raster `data:` images), instead of dropping only `javascript:`, `vbscript:`, and other `data:`. `style`
  (which can restyle or cover the page) and form `action`/`formaction` (which can post elsewhere) are dropped unless
  the host allows them: `graph.allow_html_attributes(["style"])` (Rust), `doc.allow_html_attributes([...])` (Python),
  `doc.allowHtmlAttributes([...])` (JS).

### Added

- **Sealing: lock part of a document so it can be called but not changed.** A host seals an object (a path, or a
  type as `<Name>`) and everything under it: `graph.seal_path("<Engine>", false, None)` (Rust), `doc.seal('<Engine>')`
  (Python, JS). From then on its functions, prototypes, and the fields that hold functions or sealed objects can't
  be added, removed, renamed, replaced, or moved, sealed objects can't be removed, moved, renamed, or re-attributed,
  and no other type can take a sealed type's name (it would be found first). That holds for the document's own code
  (an agent's function, a customer's rule) and for host calls alike, until the host unseals (`unseal`; documents
  can't). A refused change fails the instruction or host call that made it with a `sealed: ...` error, and nothing
  changes. Before, any code in a document could replace another part's functions (Ex.
  `parse("fn price() -> int { 0 }", <Engine>)`).
  - A document can seal parts of itself too: `seal(<Engine>)` or `seal(self.rules, true)` (Ex. in an `#[init]`),
    returning the digest, and `digest(obj)`. It's one-way: documents can't unseal, only the host can.
  - Sealed code keeps working: its arrow functions, calls, and state (fields still change; seal with `fields` to
    freeze them too: `doc.seal(path, { fields: true })`, `fields=True`). A host's `callSource` on a sealed object
    still works.
  - Enforced where the document changes, so calls cost nothing more: the Limitr engine's suite (281 tests) runs as
    fast with its whole spec sealed.
  - What it guarantees: the sealed part's code doesn't change. Functions are found by name when called, so a sealed
    function calling into an unsealed part calls whatever is there: seal everything a call relies on.
- **Attributes can change at runtime.** `obj.set_attribute(name, value = null, path = null)` and
  `obj.remove_attribute(name, path = null)` (on the object, or the field, function, or object at the path, the same
  targets as `attributes`), and `func.set_attribute(name, value = null)` / `func.remove_attribute(name)`. Changes take
  effect at once: `funcs(attributes = ..)`, running by attribute, `#[readonly]`/`#[private]`, and exports all see them.
  Before, attributes were set only by the source. Attributes are behavior, so on a sealed object they never change,
  even when its fields may (`sealed: ...`). `#[type]` and `#[init]` act when a document is parsed, so setting them
  later doesn't register a type or run anything. Documents compiled to BSTF by earlier versions still load (the new
  instructions are added after the existing ones).
- **Seal digests and signatures.** `doc.digest(path)` is a SHA-256 over the part's functions (names, parameters,
  return types, attributes, instructions) and structure, plus its fields' values with `fields`. It's the same
  whether the document was parsed or loaded from BSTF (about 15 ms for the whole Limitr spec, natively), so a host
  can check what it's about to trust: `doc.seal(path, { digest })` seals only if the digest matches, and
  `doc.seal(path, { publicKey, signature })` only if an Ed25519 signature over the digest verifies. Sign at build
  time with `StofDoc.sign(digest, secretKey)` (JS), `Doc.sign(...)` (Python), or `stof::model::seal::sign` (Rust);
  keys and signatures are base64 (or hex), and a secret key is 32 random bytes (Ex. `openssl rand -base64 32`).
  - Compiling the same source now gives the same instructions: block and switch expressions share one return tag
    (they had a random one each; a return still goes to the nearest), and while a digest is computed, arrow function
    IDs are left out and attributes are sorted (BSTF is unchanged).
  - New dependencies: `sha2` and `ed25519-dalek` (pure Rust; `curve25519-dalek` was already in the js and full builds).

- **The npm package ships the Stof skill** in `skill/stof` (`node_modules/@formata/stof/skill/stof`): SKILL.md and the
  library references, copied from `content/SKILL.md` and `docs/libs` at publish (`npm run skill`, which also refreshes
  `plugin/skills/stof`). Packages built on Stof (Ex. Limitr) can point agents at it instead of shipping their own copy.
  `npm run readme` copies the README and LICENSE into `web` the same way.

### Changed

- **Library references use `Lib::func(..)`.** Every library function's docs (and so `docs/libs`, the skill's
  references, and the stof.dev library pages) now write calls as `Num::abs(x)`, `Http::fetch(url)`, and so on, instead
  of `Num.abs(x)`. Both work, but a `.` is a path that looks for an object named `Num` first; models learn from the
  references, so they now write the form that always means the library. The skill says so too.

### Fixed

- **Python: no more panics in the binding** (49 `unwrap`s): library functions take any number of arguments (was at
  most 9), a set holding values Python can't hash (Ex. lists) comes back as a list, and a map key Python can't hash
  becomes its text, instead of a panic.

### Tests

- `tests/js/check.mjs` (build `web/dist`, then `node tests/js/check.mjs`): calls and call-backs, host promises,
  concurrent calls, the memory limit, the network guard, html, and a crash. `tests/python/smoke.py` (install the
  wheel, then run it). CI runs both: the JavaScript job builds the engine with the wasm-bindgen CLI that matches the
  crate (its version comes from `project.stof`), and the Python job builds the wheel with maturin.
- `stof run project.stof` now writes `pyproject.toml` too, with `[tool.maturin]` naming the module (`pystof`) and its
  `py` feature, so `maturin build` and `pip install .` work without changing `Cargo.toml`.

## 0.10.9

### Fixed

- **Crashes and hangs found by a new robustness test are fixed.** A panic kills the whole engine in WebAssembly, and
  hosts run text people and models write. The test (below) parses and runs about 60,000 broken and edge-case inputs
  on every run (238,000 at `STOF_FUZZ_SCALE=4`); every one now ends in a value or an error. What it found:
  - `nanoid(length)` with a length of 0, a negative one, or a huge one looped forever (the execution time limit
    can't interrupt a single call). The length must be from 1 to 4096, else the error says so.
  - `Str.at` on an empty string crashed. It returns `''`.
  - Integer overflow, which a debug build (as in CI) stops on: `Time.add_months` with a huge count (in release it
    looped for seconds; now an error), `Time.add_days` with `-Infinity` days (an error), and `List.remove_last` on an
    empty list or with no match (null, as before). Integer arithmetic itself was already safe: it becomes a float.
  - `Str.at`, `first`, `last`, and `substring` on text that isn't ASCII returned part of a character, or crashed when
    an offset fell inside one. Offsets are still bytes, like `len` and `index_of`; an offset inside a character means
    that character (`'日本'.at(1)` is `'日'`, and `substring` starts at its first byte).
- **JavaScript: a synchronous call back into a running document throws, instead of crashing the engine.** A
  `doc.lib(..)` function can still call back with the async methods (`await doc.call(..)`), which run after Stof's
  current step, as before. A synchronous method (`get`, `set`, `sync_call`, an export) called during the step
  (before the function's first await) found the document borrowed and aborted the WebAssembly module; it now throws
  "the document is busy running a step ..." with what to do instead.
- **JavaScript: a call gate that throws or rejects ends the calls with an error**, instead of crashing the engine.
  Where `setTimeout` isn't available, a long call skips its yield to the event loop instead of crashing.
- A type name that isn't a type expression (from a host or a library) is an object type's name, instead of a crash.
- **Infinity and NaN in every format.** Each value comes back as the number it was, or is written the way the format
  writes numbers:
  - JSON has no infinity or NaN: it wrote `null` (the value was lost). It writes the strings `"Infinity"`,
    `"-Infinity"`, and `"NaN"` (valid JSON; JavaScript's `Number()` reads them), and JSON import reads exactly those
    strings as the numbers. Other words (`"inf"`, `"nan"`, `"infinity and beyond"`) stay strings.
  - YAML wrote `null` too. It writes YAML's own `.inf`, `-.inf`, and `.nan`, and reads them (and the JSON words).
  - urlencoded reads `Infinity`, `-Infinity`, and `NaN` as numbers, like JSON (other words stay text, as before).
  - TOML (`inf`, `nan`), BSTF, and Stof already round-tripped.
  - Printed numbers (`str(x)`, templates, `pln`, urlencoded, XML, HTML, `stof:human`) say `Infinity`, `-Infinity`,
    and `NaN` instead of Rust's `inf`, so printed text reads back as Stof.
- **Dropped objects no longer stay in memory.** A graph kept every removed object and field in its deadpools, and
  nothing emptied them, so every object created and dropped (`using`, `drop`, `remove`, `call_source`) stayed in
  memory for the life of the document: about 1.5 to 9 KB each. A Limitr `allow()` left about 14 KB behind per call.
  Deadpools are now off by default, which is how the CLI has always run, and the same calls stay flat (0 bytes per
  call after warm-up). Affects every embedding: JavaScript and WebAssembly (`StofDoc`), Python (`Doc`), and Rust
  (`Graph::default()`).
  - Rust code that reads `node_deadpool` or `data_deadpool` (Ex. for `flush_join`) turns them on with
    `graph.set_deadpools_enabled(true)` and empties them with `flush`, `gc_table(.., true)`, or the clear functions.
- **XML export of an unnamed object failed about one time in six.** `stringify('xml', new { a: 1 })` named the root
  element after the object's random ID, which isn't an XML name when it starts with a digit. An object without a
  name of its own is written as `<root>`.
- `roundtrip_bstf_types` compared a timestamp with `<` and failed when the test ran within one millisecond; it
  compares with `<=`.

- **A passing `cargo test` reads as passing.** With `--nocapture` (as CI ran it) a green run printed hundreds of
  lines that looked like failures: errors and warnings from tests that check errors, and the readable-export test's
  re-run of the suite, whose object ID tests fail by design. Those graphs are quiet now (`Graph::quiet`, below), and
  the run prints the suite's own report and the tests' intended output.
- A name for a library that only some builds have (`Age`, `Http`, `fs`, `Image`, `Pdf`, `Md`) no longer warns
  "unknown name ... always null" in a build without it. The same document can run in a host that has it, and code
  guards it with `lib('Age')`.
- The Http tests (all features) failed whenever GitHub's limit on requests without a token was reached (403), as on
  shared CI runners. A limited response still counts as a response.
- CI runs the tests with all features too, and checks the JavaScript build. It no longer passes `--nocapture`, so a
  run shows output only for a test that fails.
- The JavaScript build no longer warns about an unused import (`imbl::vector` in the Http library).

### Added

- **Messages on asserts.** `assert`, `assert_not`, `assert_eq`, `assert_neq`, `assert_null`, and `assert_not_null`
  take an optional last argument, written first in the error: `assert_eq(total, 42, 'total after the refund')`
  fails with "total after the refund: '43' does not equal '42'". Without one, errors read as before.
- **`Infinity`, `-Infinity`, and `NaN` literals** (whole words: `Infinity_cap` and `NaNcy` are still names). The
  readable `stof` export writes them (it wrote `inf()` and `nan()`), and keeps units on an infinite value
  (`Infinity as kg`, which it used to drop).
- **The message of a caught error.** `catch (e, message)` names the readable message too (Ex. `e` is
  `'FuncArgs'` and `message` is "nanoid length must be from 1 to 4096 (got 0)"). `e` is unchanged, so code that
  compares codes keeps working, and documents compiled before 0.10.9 still run.
- **A clearer warning for a map key that's a name.** `{ b: 1 }` inside an expression is a map whose key is the
  variable `b`, not an object. When `b` isn't a variable, the warning says so and shows `new { b: .. }` (an object)
  and `{ 'b': .. }` (a text key).
- **`quiet`: print nothing to the console.** `graph.quiet(true)` (Rust), `doc.quiet()` (JS and Python) turns off
  parse warnings, test progress, init failures, and `pln`/`err`/`dbg` output, for hosts that log their own way.
  Results and errors still come back: `test` returns its report, and calls return their errors.
- `tests/robustness.rs`: every `.stof` file in the repo cut off and randomly edited, every library function called
  with edge values, and every format parsing garbage and writing odd objects. It fails on any panic, and a watchdog
  fails it when one input runs for 15 seconds. `STOF_FUZZ_SCALE=N` runs more.
- `tests/memory.rs`: calls 13 kinds of functions (objects with `using`, nested objects, arenas, `drop`, typed
  objects with constructors, `call_source`, lists, maps, try and catch) 20,000 times each, and fails if the graph
  or the heap grows (live bytes, counted by the test's own allocator).

### Changed

- The README and the package descriptions lead with what Stof is for: software that behaves differently for each
  user, starting with agents. Each customer's rules, tools, and state live in one document that an agent can edit, a
  person can review, and the app runs. The first example is a per-customer refund tool.

## 0.10.8

### Added

- **Edit Stof text in place.** `outline(text)` lists a text's fields and functions with their paths and where they
  are, from the parser itself. `edit(text, edits)` sets, adds, removes, and renames fields and functions by path
  and changes nothing else: comments, formatting, and every other definition stay exactly as they were. It's for apps
  and agents that change documents people also write by hand (Ex. a no-code editor saving into a hand-written
  policy).
  - Edits: `{ set: path, value }` (a JSON value), `{ set: path, stof }` (Stof source), `{ set_fn: path, stof }` (a
    function: an existing one keeps its attributes and doc comments unless the source starts with its own),
    `{ remove: path }`, and `{ rename: path, to }`. A path is a list of names, or names separated by dots.
  - The outline gives each definition's path, whether it's an object, its value (a field's value, or a function from
    `fn`), and its source (with its attributes and the comments directly above it).
  - A set on a field that isn't there adds it, and any objects on its path, in the style of the object it goes
    into: one field per line or on one line, its separators, and its indent. Added text uses the text's line
    endings.
  - A remove takes the definition's attributes, the comments directly above it (not past a blank line), its
    separator, and a comment at the end of its line.
  - Each edit is checked: the text has to parse before and after, a path has to be defined once, and only objects
    written inline have children. A failed edit changes nothing.
  - Nothing in the text runs: field expressions and attribute values aren't evaluated, and init functions aren't
    called. So any text is safe to outline or edit, including one a user or an agent sent.
  - Typed fields don't need their types (Ex. `Limitr policy: {..}` outlines without the Limitr engine).
  - Rust: `stof::parser::edit::{outline, edit, Edit}`; JS: `StofDoc.outline(text)` and `StofDoc.edit(text, edits)`;
    Python: `Doc.outline(text)` and `Doc.edit(text, edits)`.
- **Readable Stof export.** `stringify('stof', obj)` (and host exports in the `stof` format) now writes Stof a person
  or a model can read and edit, instead of the exact graph form:
  - objects with their types (`Plan pro: { .. }`), attributes, and doc comments
  - values as literals: units (`1GB`), versions, lists, tuples, and blobs, with `set(..)` and `map((k, v), ..)`
  - functions as their source text, when the host asked the parser to keep it (see below)
  - objects in lists as `new Type { .. }` when they only hold values, else as `#[no-field]` objects before the field
  - references to other objects as paths (`self.a`, `super.b`), and type definitions first so they're defined before
    they're used

  Function source is kept only when the host turns it on before parsing: `graph.keep_source(true)` in Rust,
  `doc.keepSource()` in JS, `doc.keep_source()` in Python. It's off by default, so documents don't hold the text of
  every function. A function without source text (not kept, or loaded from BSTF) is written as a `data@v1` block, and
  nothing is lost.
  Comments, formatting, and object IDs aren't kept. The Stof test suite, written this way and parsed back, passes
  except the tests of declared object IDs.
- **`stof:graph`** is the exact export the `stof` format used to write: IDs, references, and compiled functions as
  data blocks. `stof:human` (the same with comments) is unchanged.
- **`Obj.set(name, value)` and `Obj.unset(name, shallow = false)`:** set, create, or remove the field with exactly this
  name, never a path, so a name can have dots. They're the counterparts of `Obj.get`. `insert` and `remove` still
  take paths.
- Parse info (for editor tooling) records byte spans for fields and functions (`Def::span`).

### Changed

- **`a ?? b` costs less.** It's the value and one check now, instead of a jump to a generated tag.
- **`Age.blobify(.., 'stof', ..)` encrypts readable Stof** (the `stof` export). Decrypting with `Age.parse` reads it
  the same way. Pass `'stof:graph'` for the exact form.
- **A variable declared without a type takes no type from its value.** `let x = self.price` (a `float` field) and
  then `x = 'text'` used to fail with "cannot cast str to float". A declared type (`let x: float = ..`) still holds.
  The field itself is never changed by assigning to the variable.
- **Documents use about half the memory.** An empty document went from about 2.2 MB to 0.24 MB, and the Limitr
  engine from about 7.4 MB to 3.5 MB. BSTF is unchanged: documents written by 0.10.7 load in 0.10.8, and the reverse.
  - Function parameters (`Func::params`, `LibFunc::params`) are `Params` (`Arc<[Param]>`), sized to the parameters.
    The `imbl::Vector` they used allocated room for 64 parameters each. Rust hosts building a `LibFunc` write
    `params: params![..]` instead of `vector![..]` (or any `Arc<[Param]>`).
  - Each instruction takes less room: the few large, rarely used instructions are shared or boxed, since every
    instruction is as large as the largest.
- Resolving a call no longer copies a library function just to check that it exists (`Graph::has_libfunc(lib, name)`).

## 0.10.7

### Added

- **HTML and XML formats.** `stringify('html', obj)` and `stringify('xml', obj)` write objects as elements, from three
  attributes (plus the existing `#[no-export]`):
  - `#[tag('name')]` names the element. It can go on the field, the object, or a type (instances inherit it);
    without one, the element is named after its field.
  - `#[attr]` (or `#[attr('data-id')]`) makes a field or a function an attribute.
  - `#[text]` writes a value as escaped text inside the element. A `#[text]` function can return objects, which are
    written as elements.
  - Child objects are child elements, lists are one element per item, and other values are `<name>value</name>`, all
    in field order. Lists, maps, and objects in attributes are JSON. Null values and unmarked functions aren't
    written.
  - **HTML is safe to put in a page**, whatever the document holds (Ex. a view an AI model wrote):
    - text and attribute values are always escaped
    - `script`, `style`, `iframe`, `frame`, `object`, `embed`, `applet`, `base`, `link`, `meta`, `noscript`, and
      `template` are never written, with their content
    - `on*` attributes, `srcdoc`, and `javascript:`/`vbscript:` URLs are dropped, and so are `data:` URLs other
      than images
    - names that aren't element or attribute names are never written
    - only the standard HTML elements and custom elements (with a `-` in the name) are written by default. A host
      can allow exactly a list instead (`graph.allow_html_tags(..)` in Rust, `doc.allowHtmlTags([..])` in JS,
      `doc.allow_html_tags([..])` in Python, Ex. its own components), and documents can't change it.
    - An html export of an object without a tag is a fragment (its content, with no element around it).
  - **XML** starts with a declaration, writes empty elements as `<name/>` and booleans as `true`/`false`, and fails
    on names that aren't valid XML. Attribute values keep newlines and tabs as character references.
  - **XML import** (`parse(src, obj, 'xml')`; the new `xml` feature, in `full` and `js`, so in the CLI, Python, and
    JavaScript) is the reverse of the export, so an exported document parses back to the same document: attributes become `#[attr]` string fields, an element with
    only text becomes a string field, repeated elements become a list, and text next to attributes or elements
    becomes a `#[text]` field named `text`. Values stay strings. The root element's content goes into the object
    being parsed into, which gets `#[tag]` when the names differ. Elements with different names that alternate come
    back grouped by name.
- **Computed values in exports.** A format can ask for functions to be called before it writes (Ex. `#[attr]`
  functions and fields holding functions in html and xml). `stringify` and `blobify` call them in the running process,
  so async functions are awaited and errors are reported like any call. A computed value can be an object with
  computed values of its own. Host exports (`Graph::stringify`/`blobify` in Rust, `stringExport`/`binaryExport` in
  JS, `string_export`/`binary_export` in Python) call them too, with a runtime of their own, so an async host function
  can't finish there; call `stringify` from Stof for those. Formats implement `Format::computed` and
  `string_export_computed` (defaults: nothing to compute, the plain export).
- **`List.map(func)`, `List.filter(func)`, and `List.any(func)`.** Each calls the function for every item, in order,
  in the running process. `map` of an async function returns its promises (await the list). `any()` without a
  function still checks for values.

### Fixed

- **`Obj.run` awaits async steps.** An `async fn` step's promise was dropped, so the step finished after `run()`
  returned (and after the steps that came next). Each step now finishes before the next one starts.
- **`funcs(attributes)`, `obj.funcs(..)`, and running functions by attribute (`doc.run('attr')`, `#[main]`,
  `#[test]`) go in definition order.** They came from a hash set, so their order changed between runs. Functions on an
  object are in the order they're written; across a document, in the order of the objects that hold them.
- **`List.sort_by` is a stable sort, and an error in the compare function fails it.** Equal values could change
  order, and a compare function that threw (Ex. a parameter type that doesn't match the items) was read as "equal",
  leaving the list unsorted without an error.
- **A cast that isn't possible says so.** It failed with "not implemented"; it's now "cannot cast (int, str) to
  tup" (the value's type and the target). Ex. a parameter typed `tup`, which is an object type named `tup`: tuples
  are typed by their items, `(int, str)`.

## 0.10.6

### Fixed

- **Evaluation order.** Binary operators (`+`, `-`, `*`, `<`, `==`, `&`, ...) evaluated their right side first, and
  template strings their parts from last to first, so side effects ran out of order: on `[1, 2, 3]`,
  `items.len() + items.pop_back()` was `5` (len after the pop) instead of `6`. Everything now runs left to right, like
  calls, lists, and maps already did. Compound assignments (`x += f()`) read the variable first. Results without side
  effects are unchanged.
  - New `Base::Binary(Op)` instruction (appended; BSTF-compatible) for operands evaluated left to right. Documents
    exported before keep the original instructions and run as they did.
- **A call to a function that returns nothing gives null where its value is used.** `const x = self.log();`,
  `[1, self.log()]`, `f(self.log())`, `self.log() ?? 'default'`, and `await` on an async function that returns
  nothing (alone or in a list: `await [a(), b()]`) failed with "internal runtime error (StackError)". They're null
  now. A function that ends with a call to one that returns nothing (`fn f() { self.log() }`) still returns nothing.
  - New `ValueIns` instruction and `Base::EnsureValue` (appended; BSTF-compatible), only around calls and awaits in
    those positions.
- **Arrow functions keep the variables where they were made.** An arrow passed to another function, or stored and
  called later, lost the variables around it (`self.apply(100, (x: float): float => x * (1 + tax))` failed with a null
  error). Arrows now capture the outer variables their body uses when they're evaluated. They still see the variables
  of the function they're called from first, so code that worked before sees the same values. Assigning to a captured
  variable updates the original (`let total = 0; self.each(list, (x: int) => { total += x; });`). Captures are
  runtime only: an arrow exported to BSTF captures again when it's evaluated. An arrow made in a loop keeps the
  variables of its latest evaluation.
- **Schema rules with one parameter get the value being checked**, whatever it's named. `(v: str): bool => ...` got the
  field's name, and `(value: int): bool => ...` got the type's default, so those rules quietly checked the wrong thing.
  A rule with more parameters, or one named `schema`, `target`, `field`, or `schema_val`, is matched by name as before.
- Method calls on template strings: `` `hi ${name}`.upper() `` was a parse error.
- `Fn` library calls on a function by its path: `self.price.params()` was "function not found" (it only worked
  through a variable).
- Doc comments (`///`, `/** */`) before `root Name { }` were a parse error.
- An unknown escape in a string (Ex. `'\.'` in a regular expression) reported "expected ')'". It now says
  `unknown escape '\.' in a string`, at the escape, and suggests `\\` or a raw string (`r#"..."#`).
- **`#[run]` steps from a type run once, on the instance.** A type's object step ran twice on each instance and once
  on the type itself (changing the type's defaults), and a subtype's step ran alongside the step it was meant to
  replace. See the `Obj.run` changes below.
- **Parsing into an object again merges into its object fields** instead of replacing them. Parsing the same source
  twice (or `parse("nested: { x: 5 }", obj)`) left the old object behind as an unreachable child and dropped fields the
  new source didn't mention. Now the parse continues into the existing object, the way it does for the object it
  started in: new fields are added and existing ones updated. This applies to Stof, JSON, YAML, and TOML, and to
  objects declared twice in one document (`#[type]` objects included, so a type is no longer registered twice).
  A field that refers to an object somewhere else is still replaced.

### Added

- **Call a function from source without adding it to the document.** For one-off logic, like a check or a script
  from a model, that used to need a `drop(this);` at the end. The source's first function is called as if it were
  defined on the object (the root by default): `self` is that object, and the source's other functions are helpers
  it can call through `self`. Everything the source declares is removed after the call, even when it fails. Changes
  the function makes to the document stay. A source function with the same name as one the object already has is
  an error rather than replacing it.
  - JavaScript: `await doc.callSource(src, args = [], node = null)` and `doc.sync_callSource(...)`.
  - Python: `doc.call_source(src, args = None, node = None)`.
  - Rust: `Runtime::call_source(&mut graph, src, context, args)` (and `async_call_source`).
- **Remove a field, function, or object by path from the host**, like `drop(path)` in Stof:
  `doc.remove('pricing.old_total')` (JavaScript and Python) and `graph.remove(path, shallow)` (Rust). With
  `shallow`, a field that holds an object is removed without dropping the object. Rust also gets
  `graph.drop_path(path, context, shallow)`, which `drop` now uses.

### Changed

- **`Obj.run` steps.** Every field and function with `#[run]` is a named step (its name, or
  `#[run({'name': 'x'})]`), and:
  - Steps run in the order they're written. Before, unnumbered fields ran before unnumbered functions, and
    functions in any order.
  - A type's steps run on each instance, before the instance's new steps (base type first). Before, the instance's
    steps ran first unless the object had `#[run({'prototype': 'first'})]`.
  - A step with the same name as a type's step replaces it, in its place, so each step runs once. `#[run] step: null`
    removes a type's step.
  - A number orders every step together, like a z-index: unnumbered steps are 0, `#[run(-1)]` runs before them and
    `#[run(1)]` after. A replacing step without a number keeps the number of the step it replaces.
  - `obj.run(prototype = 'first' | 'last' | 'none' | 'only', steps = ['a', 'b'])`: which steps run (`'none'` only
    the object's own steps, `'only'` only the type's), or just the named steps in that order. An object can set
    either with its own attribute: `#[run({'prototype': 'none'})]`, `#[run({'steps': [...]})]`.
  - Numbered steps, `args`, nested objects, and lists of steps (pipelines) work as before.
- Faster number parsing: a number not followed by a unit (most of them) skips the unit lookup, which was a large
  share of parse time in function-heavy documents. Parsing stays as fast as 0.10.5 with this release's other changes.
- **`pln`, `dbg`, and `err` write to the console in JavaScript** (`console.log` and `console.error`), with the same
  formatting as the native runtime. Before, their output was lost in WebAssembly unless the host replaced `Std.pln`.
- JavaScript `doc.stringify(format, node)`, `doc.blobify(format, node)`, and `doc.record(node)`, and Python
  `Doc.string_export` and `Doc.binary_export`, take an object's path (Ex. `'config.production'`) as well as its ID,
  like `get`, `set`, and `call`.

### Agent skill

- `#[private]` limits which functions can read a field; it doesn't keep the field out of exports (`#[no-export]`
  does). The skill said otherwise.
- Notes on one-parameter schema rules and arrow function captures.
- `#[run]` steps: definition order, type steps and overrides, numbers, and `run(steps = ..)`.
- Host `callSource`/`call_source` and `remove` in the embedding examples.

## 0.10.5

### Added

- **Parse info for editor tooling** (`parser::info`, used by the Stof language server, `stof lsp`).
  `parse_with_info(graph, format, path, overlay, profile)` parses a Stof file, or a whole package (`"pkg"`) so a
  file is seen with the types and fields of its other files, and records where every root, field, function, and
  import is defined (with doc comments), plus warnings with locations. `overlay` texts are parsed instead of the
  files at those paths (Ex. unsaved editor buffers). Init functions don't run. Normal parsing is unchanged: nothing
  is recorded unless a parse asks for it.
- **Destructuring declarations.** Take values apart into variables with `let` or `const`:
  - `const { name, age: years, role = 'member', address: { city } } = user;` fields of an object (or string keys
    of a map), with renames (`age: years`), defaults for missing or null values (`role = 'member'`), and nesting.
  - `const [first, _, third] = list;` and `const (key, value) = pair;` items of a list or tuple by position
    (`_` skips one). Either bracket works for lists and tuples.
  - In loops: `for (const (key, value) in map)`, `for (const { name, age } in users)`.

  A missing field or item is null (or its default). Destructuring a value of the wrong kind (Ex. null) is an error.

## 0.10.4

### Added

- **Execution time limit for hosts.** A call fails with an execution timeout after 2 minutes (as before); hosts can
  now change it: `graph.max_execution_time = Some(duration)` (Rust), `doc.set_max_execution_time(seconds)`
  (Python), `doc.setMaxExecutionTime(ms)` (JS). `None`/`null` removes the limit.
- **HTTP host allowlist.** `graph.allow_http_hosts(["api.example.com"])` (Rust), `doc.allow_http_hosts([...])`
  (Python), `doc.allowHttp(['api.example.com'])` (JS) give the `Http` library access to those hosts only: a request
  to another host throws, and a response redirected to another host returns an error instead. An entry is a host
  (any port) or `host:port`. `allow_http()` is unchanged (any host).

### Fixed

- Parsing BSTF into an object of a document that already has some of its objects (Ex. diffing a policy with its own
  export, `parse(blobify('bstf', obj), copy, 'bstf')`) overwrote the existing objects: they moved into the import
  and were dropped with it. Objects and data whose IDs are taken now get new IDs, so the import is a copy; other
  IDs are kept, as before. (`Graph::reassign_ids_used_in`. Importing at the root is unchanged.)
- `Obj.diff` compared objects inside lists by ID, so a list of objects (Ex. price tiers parsed from JSON) always
  showed as changed. Objects now match by their fields, including inside lists, tuples, and maps. A list with any
  difference is still kept whole in the result.
- `Obj.upcast()` set the object's prototype to a data ID instead of the prototype's own prototype, so the object
  lost its type (`typename` was an ID and its functions were gone). It now moves up one type, as documented.
- Moving an object to the parent it already has (`move_node` with the current parent, Ex. `obj.move(parent)`)
  detached it: it was added to the parent (no change), then removed from its "old" parent (the same one), leaving
  an object no field could reach and nothing dropped. It's now a no-op that succeeds.

### Performance

These keep every result the same; they remove work that grew with the size of the document.

- `drop(obj)` (and `using` cleanup) removes fields anywhere that hold the dropped object or one of its children.
  That searched all of the document's data once per dropped node. Objects now track the field that holds them
  (`Node::holders`: none, one, or many/unknown), so a drop removes that field directly; only an object that more
  than one field may hold (Ex. one assigned to a variable or a second field) still searches, once per drop.
- `funcs(attributes)` (Ex. `funcs(attributes = 'my-event')`) read every node's data recursively. It's now one pass
  over the document's data.
- Prototype lookups (method calls on objects, type checks, ...) scanned all of the object's data for its prototype.
  They now go straight to it (`__proto__`, now `PROTOTYPE_DATA_NAME`), so a call on an object with many fields
  (Ex. an object of customers) no longer depends on its size.
- Loops trim their execution history in place, and method lookups split paths without allocating.

## 0.10.3

### Added

- **`using` declarations** for temporary objects: `using tmp = new { .. };` is a const variable whose object is
  dropped when its block or function ends, on every exit (end of block, `return`, `break`/`continue`, a caught or
  uncaught error), exactly like `drop(tmp)` (`#[dropped]` functions run; not after an uncaught error, where the
  process can't run anything). A plain `{ ... }` block is the scope, so `{ using scratch = new {}; .. new {} on scratch .. }`
  is an arena. Values that aren't objects, functions, or data are ignored, and dropping by hand first is fine.
  `using` is only a keyword before a name (`using = 3;` still assigns a variable named `using`).
- **`using` expressions** for temporaries with no name: `self.handle(using new { id })` drops the object when the
  enclosing block or function ends, the same as a `using` declaration.
- **`stof test --leaks`** (`Runtime::test_leaks`, `Graph::test_leaks`): runs tests one at a time and fails any test
  that leaves objects behind (created, still in the document, and not referenced by any field, directly or inside a
  list, map, set, or tuple). The report says where they are.
- Trailing commas in call arguments and parameter lists (`f(a, b,)`, `fn f(a: int, b: int,)`, arrow functions),
  matching lists, maps, sets, and tuples. Comments are allowed anywhere inside the parentheses. Before, a trailing
  comma was a parse error, or in some positions (Ex. a multi-line `map(...)` as a function's last expression)
  mis-parsed with only an "unknown name" warning.

### Rust API

- `SymbolTable::pop()` returns the values of the scope's `using` variables (to drop) instead of a bool.
- New `Base::MarkUsing` and `Base::UsingValue` instructions (appended; BSTF-compatible).

### Fixed

- `Num.round(x, places)` and `x.round(places)` with more than 9 places: the scale was an integer that overflowed,
  so `Num::round(0.0105, 12)` gave `0.010500000461931886` (and debug builds panicked). Places past f64
  precision now leave the number as-is.

## 0.10.2

### Fixed

- `typeof` and `typename` bind to the value right after them, like `!` and `-`: `typeof x == 'obj'` is
  `(typeof x) == 'obj'`. Before, they took the whole rest of the expression, so `typeof x == 'obj'` was `'bool'`
  (always truthy) and the ternary in `typeof x == 'obj' ? a : b` was typed instead of chosen. Code that meant the
  type of a larger expression needs parentheses: `typeof (a + b)`. `(typeof x) == 'obj'` still works.
- `typeof` and `typename` are whole words: `typeofx` is a name, not `typeof x`.

## 0.10.1

Package metadata only (no code changes): updated descriptions, keywords, and categories on crates.io, npm, and PyPI
to match the new README. See 0.10.0 for the release notes.

## 0.10.0

A correctness, safety, and developer-experience release. Most programs run unchanged, but several long-standing
behaviors that silently produced wrong results are now fixed or reported, and some of those fixes are breaking.
Read **Breaking changes** before upgrading.

### Highlights

- **Readable errors with locations.** Parse errors show `file:line:col` and the offending line with a caret.
  Runtime errors show a plain-English message, the line that failed (test profile), and the Stof call stack.
- **Warnings for unknown names.** A bare name that can't be a variable, parameter, root, or standard library
  function is reported at parse time (it would always be null).
- **Lexical function scopes.** Functions no longer see their caller's variables.
- **Safety.** No known input crashes or hangs the runtime anymore: a fuzzing sweep found and fixed parser hangs,
  stack overflows, panics, and an out-of-memory abort in binary (BSTF) decoding.
- **Faster.** The Limitr spec (5,000 lines) parses 60x faster (2.9s → 0.05s); function calls are ~2x faster.

### Breaking changes

| Change | Before | Now | Migrate |
|---|---|---|---|
| **Paths start at a root** | `a.b` found any object named `a` anywhere in the graph (hash order) | `a.b` requires `a` to be a graph root (`root a {}`, `import .. as a`) | Use `self.a.b`, `super.a.b`, or `root.a.b` for fields |
| **Function scopes** | A function could read (and a typo could bind to) its caller's local variables | Named functions only see their own parameters and locals; arrow functions still see the function they're defined in | Pass values as arguments |
| **Arithmetic with null** | `3 * null == 3`, `null + 1 == 1`, `let t; t += 1` worked | Error: `cannot multiply null: the right value is null or missing` | Use `??` for defaults: `(self.rate ?? 0) * 3`; initialize accumulators: `let t = 0;` |
| **Argument evaluation** | Arguments ran inside the callee after earlier params were bound (`f(1, q)` could see the callee's `q`) | Arguments are evaluated in the caller's scope before the call; defaults are evaluated in the callee (`fn f(a, b = a * 2)` works) | None, unless code relied on the old order |
| **Number methods don't mutate** | `x.abs()`, `x.round(2)` etc. rewrote `x` (even consts) | They return a new value; `x` is unchanged | Assign the result: `x = x.round(2)` |
| **Template strings are strings** | `` `${a}${b}` `` could add numbers; a null printed as empty | Always a `str`; each part prints like `str(v)`; null prints `null`; `\$` escapes a dollar | Format numbers explicitly if needed |
| **Relative imports** | Relative to the working directory | Relative to the importing file; `@pkg/x` is `stof/pkg/x` in the working directory | Fix paths that assumed the working directory |
| **Import formats** | An unknown explicit format (`import foo '..'`) silently did nothing; the "extension" was everything after the first `.` | Unknown explicit formats are errors; the real file extension picks the format; unknown extensions import as text (or bytes) | |
| **Statements** | `return x` without `;` silently mis-parsed; `letter = 1` could parse as `let ter = 1` | `return x` needs `;`; keywords must be whole words | Add the `;` |
| **Integer overflow and /0** | `i64::MAX + 1` wrapped negative; integer `/ 0` and `% 0` panicked | Overflow becomes a float; `/ 0` is `inf`, `0 / 0` and `% 0` are `NaN` | |
| **Unit conversions** | Imperial mass constants were approximate (`1lb` = 453.592g); conversions drifted | Exact factors (`1lb` = 453.59237g, `1lb → oz` is exactly 16); mixed-unit `==` compares within 1e-14 | Update exact expectations |
| **JSON non-finite numbers** | Exporting `inf`/`NaN` to JSON panicked | Exported as `null` (like `JSON.stringify`) | |
| **Sandboxed by default** | `Graph::default()` (Rust) and Python `Doc()` registered the `fs` library, `env` functions, and `Http` (Python, JS); documents could read and write files, read environment variables, import files from disk, and make network requests | None of these unless the host opts in; file and package imports are refused with a clear error | Call `graph.allow_system()` / `graph.allow_http()` (Rust), `doc.allow_system()` / `doc.allow_http()` (Python), `doc.allowHttp()` (JS). The `stof` CLI enables everything |
| **Catch values unchanged** | | `catch (e: str)` still receives the error code form (Ex. `'AssignConst'`, `FuncDne("Num.split")`) | |

**Host APIs (JS, Python, Rust):**
- `doc.get/set/call` paths are relative to the start object (the main root by default) when the first name is
  there (`doc.get('config.port')`, `doc.call('hello')`); roots, `<Types>`, and libraries work as before.
- Errors from `call`/`run` include the Stof call stack (Ex. `cannot call 'round' on null ...\n  at root.main (main.stof:12:5)`).

**Python API:** `Doc.get(path, start=None)`, `Doc.set(path, value, start=None)`, `Doc.call(path, args=None)` (a list,
a single value, or nothing), and `Doc.binary_export(format='bstf', node=None)` have defaults; passing `None`
explicitly still works.

**Rust API:**
- `Runtime::call`/`eval` errors are wrapped in the new `Error::Located(inner, stack)`; use `error.inner()` to match variants.
- `Error` displays human-readable messages (`error.code()` gives the variant name, `error.catch_value()` what a catch block sees).
- `StofParseError`: `file_path` and `location` are methods (`error.file_path()`, `error.location()`); details are in `error.info`.
- `Func` has a `src: Option<SrcLoc>` (where it's defined; not serialized).
- New `Base::Src(line, col)` instruction (debug profiles only, see below) and `Error` variants `Located`, `NullArithmetic`, `FuncArgsInfo` (appended; BSTF-compatible).

### Added

- **`allow_system()` / `allow_http()`** (Rust, Python; `allowHttp()` in JS): opt in to file system/environment and network access for documents. In JS, `allowHttp()` also adds `Http.fetch` (the native runtime's signature and response map, backed by the JS fetch API), so apps no longer need their own.
- **`Lib::func(args)`**: always calls the library, never an object or variable of that name. `Lib?::func()` is null
  when the library or function doesn't exist (Ex. optional host libraries).
- **Null-safe calls anywhere in a path:** `self.obj?.func()` (before, only a leading `?` worked for calls).
- **Qualified type names:** `<Geometry.Point>` is the nearest type `Point` under `Geometry`, from anywhere. Type
  lookup is deterministic (nearest wins, then by path).
- **Assignment onto computed targets:** `self.customer(id).type = 'x'`, `list[0].name = 'a'`.
- **Std:** `assert_null(v)`, `assert_not_null(v)`, `inf()`, `nan()`.
- **Parse warnings:** unknown bare names and functions (with location); roots, params, or locals named like a library.
- **Error reports:** `error:` message, `note:` for common mistakes (Ex. `'self.config' has no field 'rat'`), the source
  line with a caret, and `at <fn> (file:line:col)` per call. `STOF_TRACE=1` adds the low-level instruction trace.
- **Statement locations** (`file:line:col` of the failing statement) when `Profile.debug_info` is on (the test
  profile, and `stof run`). Production profiles record only where each function is defined, so BSTF documents keep
  their size (markers add ~11%).
- **Release profile:** LTO (binary 30MB → 19MB).
- **New agent skill** (`content/SKILL.md`, packaged with the library references in `content/stof.zip`): rewritten
  as a concise, verified guide (mental model, common mistakes, syntax, testing, embedding).
- **`stacker` feature** (on in `basic`, `full`, `py`; not `js`): the parser and BSTF decoder grow the stack instead
  of overflowing on deeply nested input.

### Fixed

- Test and main reports skipped functions that contained loops (their output lines vanished).
- Parsing a string with no target nested every object after the first into it (Rust `parse_stof_src`).
- `?.` in a call path threw instead of returning null.
- `void`/`null` compared unequal to themselves (a set could hold two nulls); sorting with `NaN` panicked; `min`/`max`
  with `NaN` depended on argument order.
- Integer literals above 2^53 lost precision; huge literals saturated; `0x10-1` and oversized hex literals panicked.
- wasm: integers were converted to JS as 32-bit (timestamps were mangled).
- `Http.fetch` sent no User-Agent, so APIs that require one (Ex. GitHub) rejected every request; it now sends `stof/<version>` unless the request sets its own.
- `Http.parse` (and any import by content type) didn't recognize content types with parameters, so `application/json; charset=utf-8` was imported as raw bytes instead of JSON.
- JS: when an async library function's promise rejected (Ex. a failed fetch), the error came back as the function's return value instead of being thrown, so `try`/`catch` never saw it. Rejections now throw the error message.
- JS: library functions can declare parameter names (`doc.lib('App', 'f', f, false, ['a', 'b'])`) so Stof can call them with named arguments; before, named arguments landed in the wrong position.
- JS: plain objects passed to Stof (Ex. `doc.call('f', { a: 1 })`) were converted to bytes; they're maps now, like Python dicts.
- Exceptions inside a call didn't restore the caller's scopes in the catch block.
- `stof run` / `stof test` (and `Runtime::run`/`test`) dropped errors raised before a function's call started (Ex. a
  `#[main]` or `#[test]` function with a required parameter): the run failed with no message and no function name.
- Argument errors say what's wrong: `missing argument 'units' for total(units: int, rate?: float)`, `too many
  arguments (3 given, 2 expected) ...`, `unknown argument 'x' ...` (was "invalid arguments for this function
  call"). Catch blocks still receive `'FuncArgs'`. New `Error::FuncArgsInfo` (appended; BSTF-compatible).
- Library doc examples: `Num.fract`, `Prompt.set_tag`, `Std.prompt`, and `Std.stringify` showed wrong results.
- A catch variable leaked into the enclosing scope, so a second `catch (e)` in the same function failed with
  "a variable with this name already exists". It is now scoped to its catch block.
- Import: the `../` handling, spaces in paths, double imports of one file, and a panic on relative imports without a base.
- URL-encoded parsing panicked on `nan`/`inf` words and on non-UTF-8 escapes.

### Safety and robustness

- **Hangs:** `a: new {`, `a: { b: 1`, and `root X {` at the end of input looped forever. Nested parentheses parsed in
  exponential time (12 levels took seconds).
- **Crashes:** deep nesting overflowed the stack (now an error at 128 levels, the same limit as serde_json). BSTF
  with corrupt lengths could request exabytes of memory (an uncatchable abort); decoding now never trusts lengths
  and bounds nesting (128). Data too deep to decode is an error instead of being silently dropped.
- **Panics → errors:** number literals of only `_`, blob bytes over 255, a failing switch case value, object
  `#[init]` errors, invalid age keys or data, invalid HTTP header values, out-of-range dates, JS library calls
  (any argument count now), host strings containing `_pr:_ms`, and error reporting for dropped objects.
- Verified with a mutation fuzzer over the test suite: 40k parsed documents, 1.5k executed, 20k corrupted BSTF
  blobs, with no panics or hangs.

### Performance

- Parsing: errors are recorded without allocating and formatted once; keyword statements dispatch directly; nested
  parentheses parse once. Limitr spec: 2.9s → 0.05s.
- Runtime: instruction queues are plain deques, the clock is checked every 256 instructions, internal tags are
  counters. 200k function calls: 2.9s → 1.5s; 1M loop iterations: 4.1s → 3.0s.

### Dependencies

- Security: all 13 `cargo audit` vulnerabilities fixed (bytes, crossbeam-epoch, h2, rustls, rustls-webpki, time,
  imbl-sized-chunks, lopdf, pyo3). `npm audit` (web): 0.
- Upgraded: imbl 7, lopdf 0.45, pyo3 0.29, wasm-bindgen 0.2.129 (the wasm-bindgen CLI must match), and patch updates.
- Added: `stacker` (optional, native only).
