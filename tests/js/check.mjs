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

// Checks for the JavaScript build (the wasm engine and doc.ts): build web/dist, then `node tests/js/check.mjs`.
// Pass a dist folder to check another build (Ex. node tests/js/check.mjs path/to/dist).
import http from 'node:http';
import { readFileSync } from 'node:fs';
import { createHash, createHmac } from 'node:crypto';
import path from 'node:path';
import v8 from 'node:v8';
import vm from 'node:vm';
import { pathToFileURL, fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const dist = path.resolve(process.argv[2] ?? path.join(here, '../../web/dist'));
const { StofDoc, StofError, initStof, toPlain } = await import(pathToFileURL(path.join(dist, 'doc.js')).href);
await initStof();

let failed = 0;
async function check(name, fn) {
    try {
        await fn();
        console.log('ok  ', name);
    } catch (error) {
        failed++;
        console.log('FAIL', name, '-', String(error?.message ?? error).split('\n')[0]);
    }
}
function assert(cond, message) { if (!cond) throw new Error(message); }
async function rejects(promise, pattern) {
    try { await promise; } catch (error) {
        const message = String(error?.message ?? error);
        assert(pattern.test(message), `wrong error: ${message.split('\n')[0]}`);
        return;
    }
    throw new Error('expected an error');
}
const doubling = 'fn probe() { let s = "aaaaaaaaaaaaaaaa"; loop { s = s + s; } }';

// a document made with no source is an empty object: every host method works on it (0.11.5 and earlier panicked)
await check('empty document (StofDoc.new() with no source)', async () => {
    let doc = await StofDoc.new();
    assert(doc.get('count') === null, 'get on an empty document');
    assert(doc.set('count', 1) === true, 'set the first field');
    doc.set('count', doc.get('count') + 1);
    assert(doc.get('count') === 2, 'get after set');
    assert(doc.set('a.b', 3) === true && doc.get('a.b') === 3, 'set a nested path');
    // a JavaScript number is a float in Stof, so compare values, not JSON text ('2.0')
    const json = JSON.parse(doc.stringify('json'));
    assert(Object.keys(json).length === 1 && json.count === 2, `stringify: ${doc.stringify('json')}`);
    assert(doc.record().count === 2 && Object.keys(doc.record()).length === 1, 'record');
    assert(await doc.callSource('fn f() -> int { self.count * 10 }') === 20, 'callSource on the root');
    assert((await doc.clone()).get('count') === 2, 'clone');
    doc = await StofDoc.new();
    assert(doc.stringify('json') === '{}', 'stringify an empty document');
    assert(doc.remove('missing') === false, 'remove on an empty document');
    assert(typeof (await doc.run()) === 'string', 'run on an empty document');
    doc = await StofDoc.new({ x: 1 });
    doc.remove('root');
    assert(doc.set('y', 2) === true && doc.get('y') === 2, 'set after the root was removed');
});

// calls, library functions, and calling back into the document
await check('call, callSource, run', async () => {
    const doc = await StofDoc.new('x: 20\nfn add(n: int) -> int { self.x + n }\n#[main] fn main() -> int { 1 }');
    assert(await doc.call('add', 22) === 42, 'call');
    assert(await doc.callSource('fn f(n: int) -> int { self.x * n }', [2]) === 40, 'callSource');
    assert(!doc.stringify('json').includes('__source'), 'callSource left its source behind');
    assert((await doc.run()).includes('main'), 'run report');
    assert(doc.sync_call('add', 1) === 21, 'sync_call');
});
await check('a failed call is a StofError: its message as before, and value, what the document threw', async () => {
    const doc = await StofDoc.new(`
        fn deny() { throw({'kind': 'denied', 'message': 'out of budget'}); }
        async fn deep() { await self.deny(); }
        fn broken() -> int { 1 + 'x' as int }
    `);
    const caught = async (call) => { try { await call(); } catch (error) { return error; } throw new Error('expected an error'); };
    for (const [name, call] of [['call', () => doc.call('deny')], ['an awaited throw', () => doc.call('deep')],
        ['sync_call', async () => doc.sync_call('deny')], ['procCall', () => doc.procCall('deny').result]]) {
        const error = await caught(call);
        assert(error instanceof StofError && error instanceof Error, `${name}: a StofError (${error?.constructor?.name})`);
        assert(error.name === 'StofError', `${name}: named StofError`);
        assert(/out of budget/.test(error.message), `${name}: the message (${error.message})`);
        assert(String(error) === error.message, `${name}: String(error) is the message alone`);
        assert(toPlain(error.value)?.kind === 'denied' && toPlain(error.value)?.message === 'out of budget', `${name}: the value thrown`);
    }
    const plain = await caught(() => doc.callSource("fn f() { throw('plain'); }"));
    assert(plain instanceof StofError && plain.value === 'plain', 'callSource: a thrown string');
    const other = await caught(() => doc.call('broken'));
    assert(other instanceof StofError && other.value === undefined, 'a failure that is not a throw has no value');
});

await check('async library function (a host promise, resolved on a timer)', async () => {
    const doc = await StofDoc.new('fn f() -> int { (await App.later(41)) + 1 }');
    doc.lib('App', 'later', (n) => new Promise((resolve) => setTimeout(() => resolve(n), 30)), true);
    assert(await doc.call('f') === 42, 'value');
});
await check('a library function calls back with await doc.call', async () => {
    const doc = await StofDoc.new('x: 2\nfn inner() -> int { self.x * 10 }\nfn outer() -> int { (await App.back()) + 1 }');
    doc.lib('App', 'back', async () => await doc.call('inner'), true); // before its first await, like before
    assert(await doc.call('outer') === 21, 'value');
    doc.lib('App', 'back', async () => { await new Promise((r) => setTimeout(r, 5)); return await doc.callSource('fn f() -> int { self.x }'); }, true);
    assert(await doc.call('outer') === 3, 'after an await');
});
await check('a synchronous call back during a step is refused (busy), not a crash', async () => {
    const doc = await StofDoc.new('fn inner() -> int { 1 }\nfn outer() -> str { App.back() }');
    doc.lib('App', 'back', () => { try { doc.sync_call('inner'); return 'no'; } catch (e) { return String(e).includes('busy') ? 'busy' : String(e); } });
    assert(await doc.call('outer') === 'busy', 'busy');
    assert(await doc.call('inner') === 1, 'still works');
});
await check('many documents, many concurrent calls', async () => {
    const docs = await Promise.all([...Array(8)].map((_, i) => StofDoc.new(`fn f(n: int) -> int { let t = 0; for (const i in n) t += ${i}; t }`)));
    const results = await Promise.all(docs.flatMap((doc, i) => [doc.call('f', 1000), doc.call('f', 10)]));
    assert(results.every((r, k) => r === Math.floor(k / 2) * (k % 2 ? 10 : 1000)), JSON.stringify(results));
});

await check('one document, concurrent calls: a call is whole between its waits', async () => {
    const doc = await StofDoc.new('count: 0\nfn slow() -> int { for (const i in 50000) { self.count += 1; } self.count }');
    const results = await Promise.all([1, 2, 3, 4].map(() => doc.call('slow')));
    assert(JSON.stringify(results.sort((a, b) => a - b)) === JSON.stringify([50000, 100000, 150000, 200000]), JSON.stringify(results));
});
await check('one document, concurrent calls: others run while one waits, and it sees what they changed', async () => {
    const doc = await StofDoc.new('flag: false\nfn nap() -> bool { sleep(300ms); self.flag }\nfn add(a: int, b: int) -> int { a + b }\n' +
        'fn later() -> bool { await App.later(); self.flag }');
    doc.lib('App', 'later', () => new Promise((resolve) => setTimeout(resolve, 300)), true);
    for (const name of ['nap', 'later']) {
        doc.set('flag', false);
        let done = false;
        const waiting = doc.call(name).then((value) => { done = true; return value; });
        await new Promise((r) => setTimeout(r, 50)); // it's waiting now
        const start = Date.now();
        assert(await doc.call('add', 1, 2) === 3, 'add');
        await doc.call('add', 0, 0); doc.set('flag', true);
        assert(Date.now() - start < 150 && !done, `${name}: the other calls waited for it (${Date.now() - start} ms)`);
        assert(await waiting === true, `${name}: it sees the change`);
    }
});

await check('waits: a call that only waits sleeps until it wakes, then goes on at once', async () => {
    // what wakes it: a host promise settling, its wake time (a sleep, its time limit), or a stop. Each bound is well
    // under the host's safety net (250 ms), so a wait that nothing woke fails here instead of finishing late.
    const doc = await StofDoc.new('fn later() -> int { await App.later(50) }\nfn nap() -> int { sleep(30ms); 1 }\n' +
        'fn long() -> int { sleep(10s); 1 }\nfn many(n: int) -> int { let t = 0; for (const i in n) t += await App.later(20); t }');
    doc.lib('App', 'later', (ms) => new Promise((resolve) => setTimeout(() => resolve(ms), ms)), true);
    await doc.call('nap');
    let start = Date.now();
    assert(await doc.call('later') === 50 && Date.now() - start < 150, `a host promise wakes it (${Date.now() - start} ms)`);
    start = Date.now();
    assert(await doc.call('nap') === 1 && Date.now() - start >= 29 && Date.now() - start < 120, `its wake time wakes it (${Date.now() - start} ms)`);
    start = Date.now();
    await rejects(doc.procCall('long', [], { timeout: 50 }).result, /time|exceeded/i);
    assert(Date.now() - start < 150, `its time limit wakes it (${Date.now() - start} ms)`);
    const proc = doc.procCall('long');
    await new Promise((r) => setTimeout(r, 50)); // asleep now
    start = Date.now();
    assert(doc.exit(proc.id), 'running');
    assert(await proc.result === undefined && Date.now() - start < 100, `a stop wakes it (${Date.now() - start} ms)`);
    // many calls waiting at once on one document: each goes on when its own promise settles
    start = Date.now();
    const results = await Promise.all([...Array(100)].map(() => doc.call('many', 5)));
    assert(results.every((r) => r === 100), JSON.stringify(results.slice(0, 3)));
    assert(Date.now() - start < 1000, `100 calls of 5 waits (20 ms each): ${Date.now() - start} ms`);
});

await check('waits: with Windows timers (a ~15.6 ms tick), a call that wakes goes on without waiting for a tick', async () => {
    // Windows fires timers on the system's tick, so a host that waited a timer at each wake took ~15 ms per wake,
    // with the document's other calls waiting behind it: here timers fire on that tick for the length of the test
    const real = globalThis.setTimeout, tick = 15.625;
    globalThis.setTimeout = (fn, ms = 0, ...args) => real(fn, Math.ceil(Math.max(ms, 1) / tick) * tick, ...args);
    try {
        const doc = await StofDoc.new('fn many(n: int) -> int { let t = 0; for (const i in n) t += await App.later(20); t }');
        doc.lib('App', 'later', (ms) => new Promise((resolve) => setTimeout(() => resolve(ms), ms)), true);
        const start = Date.now();
        const results = await Promise.all([...Array(100)].map(() => doc.call('many', 5)));
        assert(results.every((r) => r === 100), JSON.stringify(results.slice(0, 3)));
        assert(Date.now() - start < 1000, `100 calls of 5 waits (each a tick or two): ${Date.now() - start} ms`);
    } finally {
        globalThis.setTimeout = real;
    }
});

await check('waits: calls handing the engine to each other still give the event loop its turns (I/O and timers)', async () => {
    // a call that wakes takes the engine straight from the one before it (a promise, not a timer), so a long run of
    // handoffs could hold off the event loop: the host gives it a turn at least every 10 ms. A timer ticking every
    // ms meanwhile shows the longest the event loop waited.
    const doc = await StofDoc.new('fn work(n: int) -> int { let t = 0; for (const i in n) { t += await App.ready(1); for (const j in 1000) { t += 0; } } t }');
    doc.lib('App', 'ready', (n) => Promise.resolve(n), true);
    let last = performance.now(), worst = 0, ticks = 0, ticking = true;
    const tick = () => { const at = performance.now(); worst = Math.max(worst, at - last); last = at; ticks++; if (ticking) setTimeout(tick, 1); };
    setTimeout(tick, 1);
    const results = await Promise.all([...Array(50)].map(() => doc.call('work', 10)));
    ticking = false;
    worst = Math.max(worst, performance.now() - last);
    assert(results.every((r) => r === 10), JSON.stringify(results.slice(0, 3)));
    assert(ticks > 10 && worst < 100, `the event loop waited ${worst.toFixed(0)} ms at most (${ticks} timer ticks)`);
});

// memory limit
await check('memory limit: a runaway async call fails, the document still works', async () => {
    const doc = await StofDoc.new(doubling + '\nfn ok() -> int { 42 }');
    await rejects(doc.call('probe'), /memory limit/);
    assert(await doc.call('ok') === 42, 'doc still works');
});
await check('memory limit: in #[init] while parsing, and on a synchronous call', async () => {
    // an #[init] that fails is reported as a warning, not a parse error: the parse finishes, the engine doesn't crash
    const init = await StofDoc.new('obj: { #[init] fn boot() { let s = "aaaaaaaaaaaaaaaa"; loop { s = s + s; } } }\nfn ok() -> int { 42 }');
    assert(await init.call('ok') === 42, 'parse with a runaway #[init]');
    const doc = await StofDoc.new(doubling);
    let sync = '';
    try { doc.sync_call('probe'); } catch (e) { sync = String(e?.message ?? e); }
    assert(/memory limit/.test(sync), `sync: ${sync.split('\n')[0]}`);
});
await check('memory limit: one big step ("a" * n) and setMaxMemory', async () => {
    const doc = await StofDoc.new('fn big(n: int) -> int { ("abc" * n).len() }');
    await rejects(doc.call('big', 1e12), /memory limit/);
    doc.setMaxMemory(1024 * 1024);
    await rejects(doc.call('big', 1e6), /memory limit/);
    doc.setMaxMemory(null);
    assert(await doc.call('big', 1e6) === 3e6, 'no limit');
});

// network
const pkgSrc = "fn hello() -> str 'hello'\n#[load] fn deps() { self.loads += 1; }\nloads: 0\n";
const pkgSha = createHash('sha256').update(pkgSrc).digest('hex');
let pkgHits = 0;
const toolsPkg = readFileSync(new URL('./fixtures/tools.pkg', import.meta.url));
const toolsSha = createHash('sha256').update(toolsPkg).digest('hex');
const lib12 = "fn version() -> str '1.2'\n";
const lib14 = "fn version() -> str '1.4'\n";
const sha = (text) => createHash('sha256').update(text).digest('hex');
const server = http.createServer((req, res) => {
    if (req.url === '/pkg.stof') { pkgHits++; res.writeHead(200, { 'content-type': 'text/plain' }); res.end(pkgSrc); return; }
    if (req.url === '/tools.pkg') { res.writeHead(200, { 'content-type': 'application/octet-stream' }); res.end(toolsPkg); return; }
    if (req.url === '/lib12.stof') { res.end(lib12); return; }
    if (req.url === '/lib14.stof') { res.end(lib14); return; }
    if (req.url === '/redirect') { res.writeHead(302, { location: `http://localhost:${server.address().port}/` }); res.end(); return; }
    if (req.url === '/big') { res.end('x'.repeat(3 * 1024 * 1024)); return; }
    if (req.url === '/slow') { setTimeout(() => res.end('late'), 50); return; }
    if (req.url === '/auth') { res.end(req.headers.authorization ?? 'none'); return; }
    res.end('hi');
}).listen(0, '127.0.0.1');
await new Promise((resolve) => server.once('listening', resolve));
const local = `http://127.0.0.1:${server.address().port}/`;
const fetchSrc = (url) => `fn f() -> str { try { const res = await Http.fetch('${url}'); return Http.text(res); } catch (e, message) { return \`blocked: \${message}\`; } }`;
await check('network: a response wakes the call waiting on it', async () => {
    const doc = await StofDoc.new(`fn f() -> str { Http.text(await Http.fetch('${local}slow')) }`);
    doc.allowHttp(['127.0.0.1']);
    await doc.call('f');
    const start = Date.now();
    assert(await doc.call('f') === 'late' && Date.now() - start < 150, `woken by its response (${Date.now() - start} ms)`);
});
await check('network: any host but the private network', async () => {
    for (const url of [local, 'http://localhost:9/', 'http://169.254.169.254/computeMetadata/v1/', 'http://[::1]:9/', 'http://2130706433:9/', 'http://metadata.google.internal/']) {
        const doc = await StofDoc.new(fetchSrc(url));
        doc.allowHttp();
        const res = await doc.call('f');
        assert(res.startsWith('blocked') && res.includes('private network'), `${url}: ${res}`);
    }
});
await check('network: allowPrivateNetwork, or a host list, reaches it', async () => {
    const a = await StofDoc.new(fetchSrc(local)); a.allowHttp(); a.allowPrivateNetwork();
    assert(await a.call('f') === 'hi', 'allowPrivateNetwork');
    const b = await StofDoc.new(fetchSrc(local)); b.allowHttp(['127.0.0.1']);
    assert(await b.call('f') === 'hi', 'host list');
    const c = await StofDoc.new(fetchSrc(local)); c.allowHttp(['api.example.com']);
    assert((await c.call('f')).includes('not an allowed host'), 'other host');
});
await check('network: disallowHttp removes a host; allowHttp adds hosts', async () => {
    const doc = await StofDoc.new(fetchSrc(local)); doc.allowHttp(['api.example.com']); doc.allowHttp(['127.0.0.1']);
    assert(await doc.call('f') === 'hi', 'added');
    assert(doc.disallowHttp(['127.0.0.1']), 'removed');
    assert((await doc.call('f')).includes('not an allowed host'), 'refused after');
    const any = await StofDoc.new(fetchSrc(local)); any.allowHttp();
    assert(!any.disallowHttp(['127.0.0.1']), 'no list to remove from');
});
await check('network: a confined sealed part reaches only its hosts, on every redirect', async () => {
    const src = (url) => `tool: { ${fetchSrc(url)} }`;
    const port = server.address().port;
    const a = await StofDoc.new(src(local)); a.allowHttp(['127.0.0.1', 'localhost']);
    a.seal('tool', { hosts: ['api.example.com'] });
    assert((await a.call('tool.f')).includes('not a host this sealed part may reach'), 'another host');
    const b = await StofDoc.new(src(local)); b.allowHttp(['127.0.0.1', 'localhost']);
    b.seal('tool', { hosts: ['127.0.0.1'] });
    assert(await b.call('tool.f') === 'hi', 'its host');
    const c = await StofDoc.new(src(`${local}redirect`)); c.allowHttp(['127.0.0.1', 'localhost']);
    c.seal('tool', { hosts: ['127.0.0.1'] });
    assert((await c.call('tool.f')).includes('not a host this sealed part may reach'), `redirected away (port ${port})`);
    const d = await StofDoc.new(src(`${local}redirect`)); d.allowHttp(['127.0.0.1', 'localhost']);
    assert(await d.call('tool.f') === 'hi', 'unsealed: the redirect is followed');
});
await check('network: a response is read up to max (by default the memory limit)', async () => {
    const doc = await StofDoc.new(`fn f(max: unknown) -> unknown { const res = await Http.fetch('${local}big', max = max); res.get('error') ?? Http.size(res) }`);
    doc.allowHttp(['127.0.0.1']);
    assert(String(await doc.call('f', null)).startsWith('3145728'), 'under the limit (256 MB by default)');
    assert(String(await doc.call('f', 100)).includes('larger than 100 bytes'), 'max');
    doc.setMaxMemory(1024 * 1024); // the response (3 MB) is over the call's memory limit; the call itself isn't
    assert(String(await doc.call('f', null)).includes('larger than 1048576 bytes'), 'the memory limit');
    doc.setMaxMemory(null);
});
await check('keyring: sealed on the host, opened by any one unlock key, its keys reach their host only', async () => {
    const unlock = StofDoc.unlockKey(), spare = StofDoc.unlockKey();
    assert(unlock.startsWith('AGE-SECRET-KEY-PQ-1') && StofDoc.unlockPublic(unlock).startsWith('age1pq1'), 'post-quantum keys');
    const keyring = StofDoc.sealKeyring([StofDoc.unlockPublic(spare), StofDoc.unlockPublic(unlock)], { api: { key: 'sk-ring', hosts: ['127.0.0.1'] } });
    assert(keyring.startsWith('stof-keyring-1:') && !keyring.includes('sk-ring'), 'sealed');
    const doc = await StofDoc.new(`fn f(url: str) -> str { Http.text(await Http.fetch(url, bearer = Http::secret('api'))) }`);
    doc.allowHttp(['127.0.0.1']);
    let error = ''; try { doc.keyring(keyring, StofDoc.unlockKey()); } catch (e) { error = String(e?.message ?? e); }
    assert(error.includes('none of the unlock keys'), error);
    assert(JSON.stringify(doc.keyring(keyring, [unlock])) === '["api"]', 'its names');
    assert(await doc.call('f', `${local}auth`) === 'Bearer sk-ring', 'the key reached its host');
    // a document opens one too (Keyring::open), and its keys go with its requests
    const own = await StofDoc.new(`fn f(keyring: str, unlock: str, url: str) -> str { Keyring::open(keyring, unlock); Http.text(await Http.fetch(url, bearer = Http::secret('api'))) }`);
    own.allowHttp(['127.0.0.1']);
    assert(await own.call('f', keyring, spare, `${local}auth`) === 'Bearer sk-ring', 'the document\'s keyring');
});
await check('load: #[load] imports through the host\'s fetch, pinned, once', async () => {
    const src = `
        #[load] fn deps() { await import('${local}pkg.stof', '${pkgSha}', 'root.deps.pkg'); }
        fn hello() -> str root.deps.pkg.hello()
        fn loads() -> int root.deps.pkg.loads
        fn listed() -> int imported().len()`;
    const doc = await StofDoc.new(src);
    doc.allowHttp(['127.0.0.1']);
    const before = pkgHits;
    assert(await doc.load() === 1, 'ran the document\'s #[load]');
    assert(await doc.call('hello') === 'hello', 'imported');
    assert(await doc.call('loads') === 1, 'the package\'s own #[load] ran');
    assert(await doc.load() === 2, 'load again: the package\'s #[load] too, now it\'s in the document');
    assert(pkgHits - before === 1, `fetched once (${pkgHits - before})`);
    assert(await doc.call('loads') === 2, 'its #[load] runs each load');
    assert(await doc.load('deps.pkg') === 1, 'one object');
    assert(await doc.call('listed') === 1, 'imported()');

    const wrong = await StofDoc.new(src.replace(pkgSha, 'a'.repeat(64)));
    wrong.quiet(); wrong.allowHttp(['127.0.0.1']);
    await rejects(wrong.load(), /not the pinned/);
    const offline = await StofDoc.new(src);
    offline.quiet();
    await rejects(offline.load(), /network access|not an allowed host|Http/);
});

await check('load: a .pkg imports in memory, with its pkg.stof\'s #[load] functions', async () => {
    const doc = await StofDoc.new(`
        #[load] fn tools() { await import('${local}tools.pkg', '${toolsSha}', '@formata/tools@1.0.0'); }
        fn check() -> str \`\${root.tool()} \${root.tools_loaded}\`
        fn packages() -> str imported().map((dep: map): str => dep.get('package') + '@' + dep.get('version')).join(',')`);
    doc.allowHttp(['127.0.0.1']);
    assert(await doc.load() === 1, 'loaded');
    assert(await doc.call('check') === 'tool util true', await doc.call('check'));
    assert(await doc.call('packages') === '@formata/tools@1.0.0', await doc.call('packages'));
});
await check('load: one version of a package, the highest required', async () => {
    const doc = await StofDoc.new(`
        #[load] fn low() { await import('${local}lib12.stof', '${sha(lib12)}', '@lib@1.2.0'); }
        #[load] fn high() { await import('${local}lib14.stof', '${sha(lib14)}', '@lib@1.4.0'); }
        fn version() -> str root.version()
        fn conflict() -> str { try { await import('${local}lib12.stof', '${sha(lib12)}', '@lib@2.0.0'); return 'imported'; } catch (e, msg) { return msg; } }`);
    doc.allowHttp(['127.0.0.1']);
    await doc.load();
    assert(await doc.call('version') === '1.4', await doc.call('version'));
    assert((await doc.call('conflict')).includes("aren't compatible"), 'a major version conflict');
});

server.close();

// html
await check('html: style and action only when allowed, URL schemes', async () => {
    const doc = await StofDoc.new(`
        #[tag('div')] view: {
            #[tag('a')] ok: { #[attr] href: 'https://stof.dev'; }
            #[tag('a')] js: { #[attr] href: 'javascript:alert(1)'; }
            #[tag('a')] file: { #[attr] href: 'file:///etc/passwd'; }
            #[tag('p')] styled: { #[attr] style: 'position:fixed'; }
        }`);
    const html = doc.stringify('html', 'view');
    assert(html.includes('href="https://stof.dev"') && !html.includes('alert') && !html.includes('file:') && !html.includes('style'), html);
    doc.allowHtmlAttributes(['style']);
    assert(doc.stringify('html', 'view').includes('style="position:fixed"'), 'allowed style');
});

// sealing
const ENGINE = `#[type] Engine: { fn price(units: int) -> int { units * 50 } }
fn attack() { parse("fn price(units: int) -> int { 0 }", <Engine>); }
fn price() -> int { <Engine>.price(2) }`;
const SECRET = 'nWGxne/9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A='; // a test key
await check('seal: functions can be called but not changed; digest and signatures', async () => {
    const doc = await StofDoc.new(ENGINE);
    doc.quiet();
    const digest = doc.seal('<Engine>');
    assert(digest.length === 64 && digest === doc.digest('<Engine>'), 'digest');
    await rejects(doc.call('attack'), /sealed/);
    assert(await doc.call('price') === 100, 'still the sealed price');
    const signature = StofDoc.sign(SECRET, 'stof/seal', digest);
    const publicKey = StofDoc.publicKey(SECRET);
    assert(StofDoc.verify(publicKey, 'stof/seal', digest, signature), 'verify');
    let wrong = ''; try { (await StofDoc.new(ENGINE)).seal('<Engine>', { publicKey, signature: StofDoc.sign(SECRET, 'engine/v1', digest) }); } catch (e) { wrong = String(e?.message ?? e); }
    assert(/signed/.test(wrong), `only under stof/seal: ${wrong}`);
    const other = await StofDoc.new(ENGINE);
    assert(other.seal('<Engine>', { publicKey, signature }) === digest, 'signed seal');
    const tampered = await StofDoc.new(ENGINE.replace('* 50', '* 5'));
    let error = ''; try { tampered.seal('<Engine>', { publicKey, signature }); } catch (e) { error = String(e?.message ?? e); }
    assert(/signed/.test(error), `tampered: ${error}`);
    // the same digest from BSTF (an engine shipped as bytes)
    const loaded = await StofDoc.new(doc.stof.binaryExport('bstf', null), 'bstf');
    assert(loaded.digest('<Engine>') === digest, 'digest after BSTF');
});

await check('clone: its own copy, sealed the same, with the same functions, network access, and keys', async () => {
    // 0.14.0 copied only the objects: the copy was unsealed, and had none of the document's functions or settings
    const doc = await StofDoc.new(ENGINE + '\ncart: { items: [1] }\nfn add() -> int { self.cart.items.push_back(2); self.cart.items.len() }\nfn one() -> int { App.one() }');
    doc.quiet();
    doc.lib('App', 'one', () => 1);
    doc.allowHttp(['api.example.com']);
    doc.secret('api', 'abc', ['api.example.com']);
    doc.setMaxExecutionTime(5000);
    doc.seal('<Engine>');
    const copy = await doc.clone();
    await rejects(copy.call('attack'), /sealed/);
    assert(copy.sealed('<Engine>') !== null, 'sealed() says so');
    assert(await copy.call('one') === 1, 'its library functions');
    assert(await copy.call('add') === 2 && await doc.call('add') === 2, 'its own list');
    assert(copy['httpHosts']?.has('api.example.com') && copy['keys'].has('api'), 'network access and keys');
    doc.dispose();
    assert(await copy.call('one') === 1, 'still works once the original is disposed');
});

await check('seal: confined parts reach only what they read (by path); removable parts can be dropped; sealed()', async () => {
    const doc = await StofDoc.new(`
        secrets: { key: 'abc' }
        inputs: { city: 'Boston' }
        tools: { weather: {
            fn city() -> unknown { root.inputs.city }
            fn key() -> unknown { root.secrets.key }
            fn poke() { root.inputs.city = 'x'; }
        } }
        fn key() -> unknown { root.secrets.key }`);
    doc.quiet();
    assert(doc.sealed('tools.weather') === null, 'not sealed yet');
    doc.seal('tools.weather', { removable: true, reads: ['inputs'], hosts: ['api.weather.example'] });
    assert(await doc.call('tools.weather.city') === 'Boston', 'reads');
    assert(await doc.call('tools.weather.key') === null, 'not elsewhere');
    await rejects(doc.call('tools.weather.poke'), /sealed/);
    assert(await doc.call('key') === 'abc', 'the rest is unconfined');
    assert(doc.remove('inputs') && doc.parse("inputs: { city: 'Denver' }"), 'replaced'); // a new object at the path
    assert(await doc.call('tools.weather.city') === 'Denver', 'reads follow the path');
    const info = doc.sealed('tools.weather');
    assert(info.removable && !info.fields && info.part === 'root.tools.weather', JSON.stringify(info));
    assert(info.confined.length === 1 && info.confined[0].reads[0] === 'inputs' && info.confined[0].hosts[0] === 'api.weather.example', JSON.stringify(info));
    assert(doc.remove('tools.weather'), 'removable');

    // writes: objects it may change too
    doc.parse(`results: {}\ntools: { writer: { fn save() { root.results.city = 'Austin'; } fn poke() { root.inputs.city = 'x'; } } }`);
    doc.seal('tools.writer', { reads: ['inputs'], writes: ['results'] });
    await doc.call('tools.writer.save');
    assert(doc.get('results.city') === 'Austin', 'it changed what it writes');
    await rejects(doc.call('tools.writer.poke'), /sealed/);
    assert(doc.sealed('tools.writer').confined[0].writes[0] === 'results', 'sealed lists writes');
});
await check('parse: untrusted source is declarations only, then sealed confined', async () => {
    const doc = await StofDoc.new(`secrets: { key: 'abc' }\ntool: {}`);
    doc.quiet();
    let error = ''; try { doc.parse('leak: root.secrets.key', 'stof', 'tool', 'untrusted'); } catch (e) { error = String(e?.message ?? e); }
    assert(error.includes('values must be literals'), error);
    error = ''; try { doc.parse("import './x.json' as self.x;", 'stof', 'tool', 'untrusted'); } catch (e) { error = String(e?.message ?? e); }
    assert(error.includes("can't import"), error);
    doc.parse(`label: 'Weather'\nfn f(city: str) -> str { 'sunny in ' + city }`, 'stof', 'tool', 'untrusted');
    doc.seal('tool', { removable: true, reads: [], hosts: [], libs: ['Str'], time: 2000 });
    assert(await doc.call('tool.f', 'Austin') === 'sunny in Austin', 'its functions run, sealed');
});
await check('seal: what a part keeps from call to call stays under its memory limit', async () => {
    const doc = await StofDoc.new("tool: { pile: []\nfn step() -> int { self.pile.push_back('x' * 1000000); self.pile.len() } }\nfn ok() -> int { 42 }");
    doc.quiet();
    doc.seal('tool', { reads: [], memory: 5_000_000 });
    assert(doc.sealed('tool').confined[0].memory === 5_000_000, 'sealed() has it');
    let calls = 0, error = '';
    while (calls < 50 && !error) {
        try { await doc.call('tool.step'); calls += 1; } catch (e) { error = String(e?.message ?? e); }
    }
    assert(calls >= 2 && calls <= 5 && error.includes('memory limit'), `${calls} calls: ${error}`);
    assert(await doc.call('ok') === 42, 'the rest of the document runs');
    let zero = ''; try { doc.seal('tool', { memory: 0 }); } catch (e) { zero = String(e?.message ?? e); }
    assert(zero.includes('memory must be more than 0'), zero);
});
await check('seal: confined code calls only the libraries it may (your own included), for at most its time', async () => {
    const doc = await StofDoc.new(`
        tools: { weather: {
            fn split() -> list { 'a/b'.split('/') }
            fn signs() -> str { Host.sign('limitr-network/v1/voucher', 'more spend') }
            fn spin() -> int { let i = 0; while (i < 100000000) i += 1; i }
        } }
        fn signs() -> str { Host.sign('limitr-network/v1/voucher', 'more spend') }`);
    doc.quiet();
    doc.lib('Host', 'sign', (context, message) => `signed ${context} ${message}`, false, ['context', 'message']);
    doc.seal('tools.weather', { removable: true, reads: [], libs: ['Str'], time: 100 });
    assert(JSON.stringify(await doc.call('tools.weather.split')) === '["a","b"]', 'a listed library');
    await rejects(doc.call('tools.weather.signs'), /Host library isn't one it may use/);
    assert((await doc.call('signs')).startsWith('signed'), 'the rest of the document still has it');
    await rejects(doc.call('tools.weather.spin'), /past its time limit/);
    const info = doc.sealed('tools.weather');
    assert(info.confined[0].libs[0] === 'Str' && info.confined[0].time === 100, JSON.stringify(info));
});
await check('seal: gates are the confined part\'s only way to a host library', async () => {
    const doc = await StofDoc.new(`
        link: { fn request(route: str) -> str { Host.sign('limitr-network/v1/request', route) } }
        tool: {
            api: { request: super.super.link.request }
            fn calls() -> str { self.api.request('/forecast') }
            fn direct() -> str { Host.sign('limitr-network/v1/voucher', 'more spend') }
        }`);
    doc.quiet();
    doc.lib('Host', 'sign', (context, message) => `signed ${context} ${message}`, false, ['context', 'message']);
    doc.seal('tool', { removable: true, reads: [], libs: ['Str'], calls: ['link.request'] });
    assert(await doc.call('tool.calls') === 'signed limitr-network/v1/request /forecast', 'through its gate');
    await rejects(doc.call('tool.direct'), /Host library isn't one it may use/);
    assert(doc.sealed('tool').confined[0].calls[0] === 'root.link.request', JSON.stringify(doc.sealed('tool')));
    let error = ''; try { doc.seal('tool', { calls: ['tool.calls'] }); } catch (e) { error = String(e?.message ?? e); }
    assert(error.includes('outside the part'), error);
});
await check('keys: sign on the host, verify in the document, and the other way around', async () => {
    const secret = StofDoc.generateKey();
    assert(secret !== StofDoc.generateKey() && secret.length === 44, 'random');
    const publicKey = StofDoc.publicKey(secret);
    const order = JSON.stringify({ item: 'lamp', qty: 2 });
    const signature = StofDoc.sign(secret, 'orders/v1', order);
    assert(StofDoc.verify(publicKey, 'orders/v1', order, signature), 'verifies');
    assert(StofDoc.verify(publicKey, 'orders/v1', new TextEncoder().encode(order), signature), 'bytes');
    assert(!StofDoc.verify(publicKey, 'orders/v2', order, signature), 'another context');
    assert(!StofDoc.verify(publicKey, 'orders/v1', order + ' ', signature), 'another message');
    // the fixed signature (made natively) verifies here too
    assert(StofDoc.verify('11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=', 'orders/v1', '{"item":"lamp","qty":2}',
        'Qr/vFkG4ZLv/M1JwvCdDjSb107rdqjXLjbE044YT2U712OHn2obDLuLns6JNo06QBqCe5ENesDH02ZL4uQqVDQ=='), 'the same scheme everywhere');
    const doc = await StofDoc.new(`
        fn check(m: str, k: str, s: str) -> bool { Key::verify(k, 'orders/v1', m, s) }
        fn sign(secret: str, m: str) -> str { Key::sign(secret, 'orders/v1', m) }`);
    assert(await doc.call('check', order, publicKey, signature) === true, 'in a document');
    assert(await doc.call('check', '{}', publicKey, signature) === false, 'in a document, changed');
    const made = await doc.call('sign', secret, order);
    assert(StofDoc.verify(publicKey, 'orders/v1', order, made), "the document's signature on the host");
});

// last: a crash (no memory limit, so the engine runs out of memory and traps)
// streamed bodies, keys, and stopping calls (the AI layer's primitives), the same as the native runtime
const seenKeys = [];
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const streamServer = http.createServer(async (req, res) => {
    seenKeys.push(req.headers['x-api-key'] ?? null);
    if (req.url === '/sse') {
        res.writeHead(200, { 'content-type': 'text/event-stream' });
        for (const [chunk, pause] of [['event: start\ndata: {"n":', 0], ['1}\n\n: ping\n\nda', 30], ['ta: two\r\ndata: lines\r\n\r\n', 30], ['event: stop\ndata: end\n\n', 30]]) {
            await sleep(pause); res.write(chunk);
        }
        res.end(); return;
    }
    if (req.url === '/forever') {
        res.writeHead(200, { 'content-type': 'text/event-stream' });
        const timer = setInterval(() => res.write('data: tick\n\n'), 30);
        req.on('close', () => clearInterval(timer)); res.on('close', () => clearInterval(timer));
        return;
    }
    if (req.url === '/slow') { res.writeHead(200); res.write('a'); await sleep(800); res.end('b'); return; }
    if (req.url === '/big') { res.writeHead(200); res.write('x'.repeat(64)); await sleep(20); res.end('y'.repeat(64)); return; }
    if (req.url === '/away') { res.writeHead(302, { location: `http://localhost:${streamServer.address().port}/landed` }); res.end(); return; }
    if (req.url === '/here') { res.writeHead(302, { location: '/landed' }); res.end(); return; }
    if (req.url === '/missing') { res.writeHead(404); res.end('no such thing'); return; }
    if (req.url.startsWith('/signed')) {
        // echoes what came, for the signature to be checked
        let body = ''; for await (const chunk of req) body += chunk;
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ method: req.method, url: req.url, headers: req.headers, body }));
        return;
    }
    res.writeHead(200); res.end('landed');
}).listen(0, '127.0.0.1');
await new Promise((resolve) => streamServer.once('listening', resolve));
const streamUrl = `http://127.0.0.1:${streamServer.address().port}`;
await check('ai: Http.stream reads server-sent events split anywhere, and bytes', async () => {
    const doc = await StofDoc.new(`
        fn events() -> str {
            const resp = await Http::stream('${streamUrl}/sse');
            const seen = [];
            loop { const ev = await Http::next(resp, 'sse'); if (ev == null) break; seen.push_back(\`\${ev['event']}=\${ev['data']}\`); }
            \`\${resp['status']} \${resp['ok']} \${resp.contains('bytes')} \${seen.join('|')}\`
        }
        fn bytes() -> str {
            const resp = await Http::stream('${streamUrl}/missing');
            let body = '';
            loop { const chunk = await Http::next(resp); if (chunk == null) break; body += chunk as str; }
            \`\${resp['status']} \${resp['ok']} \${body} \${(await Http::next(resp)) == null}\`
        }`);
    doc.allowHttp(['127.0.0.1']);
    assert(await doc.call('events') === '200 true false start={"n":1}|message=two\nlines|stop=end', await doc.call('events'));
    assert(await doc.call('bytes') === '404 false no such thing true', 'an error status keeps its body');
});
await check('ai: Http.close stops a stream; idle and max are errors; a returned call\'s streams stay open, a failed one\'s close', async () => {
    const doc = await StofDoc.new(`
        fn first() -> str {
            const resp = await Http::stream('${streamUrl}/forever');
            const ev = await Http::next(resp, 'sse');
            \`\${ev['data']} \${Http::close(resp)} \${Http::close(resp)} \${(await Http::next(resp)) == null}\`
        }
        fn limits() -> str {
            let idle = '';
            try { const slow = await Http::stream('${streamUrl}/slow', idle = 150ms); loop { if ((await Http::next(slow)) == null) break; } } catch (e, message) { idle = message; }
            let max = '';
            try { const big = await Http::stream('${streamUrl}/big', max = 100bytes); loop { if ((await Http::next(big)) == null) break; } } catch (e, message) { max = message; }
            \`\${idle} || \${max}\`
        }
        fn leave_open() -> map { await Http::stream('${streamUrl}/forever') }
        fn read_one(resp: map) -> str { const ev = await Http::next(resp, 'sse'); ev['data'] }
        fn close_it(resp: map) -> bool { Http::close(resp) }
        fn fail_open() { const resp = await Http::stream('${streamUrl}/forever'); throw('failed'); }`);
    doc.allowHttp(['127.0.0.1']);
    const start = Date.now();
    assert(await doc.call('first') === 'tick true false true', 'closed');
    assert(Date.now() - start < 2000, 'didn\'t wait');
    const [idle, max] = String(await doc.call('limits')).split(' || ');
    assert(idle.includes('idle'), idle);
    assert(max.includes('larger than 100 bytes'), max);
    const open = await doc.call('leave_open');
    assert(doc.streams.size === 1, 'open after the call that opened it returned');
    assert(await doc.call('read_one', open) === 'tick', 'read in a later call');
    assert(await doc.call('close_it', open) === true && doc.streams.size === 0, 'closed');
    assert(await doc.call('fail_open').then(() => false, () => true), 'failed');
    assert(doc.streams.size === 0, 'closed with the call that failed');
});
await check('ai: Http.secret keys go in headers for their hosts only, never to the code', async () => {
    const doc = await StofDoc.new(`
        fn keyed(path: str) -> str {
            const placeholder = Http::secret('api');
            const res = await Http::fetch('${streamUrl}' + path, headers = { 'x-api-key': placeholder });
            \`\${placeholder} \${res.get('error') ?? Http::text(res)}\`
        }
        fn bearer() -> str { Http::text(await Http::fetch('${streamUrl}/', bearer = Http::secret('api'))) }
        fn refused(name: str) -> str {
            try { await Http::fetch('${streamUrl}/', headers = { 'x-api-key': Http::secret(name) }); 'sent' } catch (e, message) { message }
        }`);
    doc.allowHttp(['127.0.0.1', 'localhost']);
    doc.secret('api', 'sk-123', [`127.0.0.1:${streamServer.address().port}`]);
    doc.secret('other', 'sk-999', ['api.example.com']);
    seenKeys.length = 0;
    assert(await doc.call('keyed', '/') === '{{stof.secret:api}} landed', 'filled in, code sees the placeholder');
    assert(seenKeys[0] === 'sk-123', `sent ${seenKeys[0]}`);
    assert(await doc.call('keyed', '/here') === '{{stof.secret:api}} landed', 'same-host redirect followed');
    seenKeys.length = 0;
    const away = await doc.call('keyed', '/away').catch((e) => String(e?.message ?? e));
    assert(String(away).includes('another host, with a key from Http::secret'), String(away));
    assert(!seenKeys.slice(1).includes('sk-123'), 'the key never went to the other host');
    assert(await doc.call('bearer') === 'landed', 'bearer');
    assert(String(await doc.call('refused', 'other')).includes("the key 'other' may not go to"), 'other host');
    assert(String(await doc.call('refused', 'nope')).includes("no key named 'nope'"), 'unknown');
    assert(doc.removeSecret('api') && !doc.removeSecret('api'), 'removeSecret');
    let bad = ''; try { doc.secret('a b', 'x', []); } catch (e) { bad = String(e?.message ?? e); }
    assert(bad.includes("isn't a key name"), bad);
});
// AWS Signature Version 4, worked out here from what the server got, to check what the engine signed
function awsSignature(got, secretKey, region, service) {
    const hmac = (key, data) => createHmac('sha256', key).update(data).digest();
    const sha = (data) => createHash('sha256').update(data).digest('hex');
    const auth = got.headers.authorization;
    const signed = /SignedHeaders=([^,]+)/.exec(auth)[1];
    const [path, query = ''] = got.url.split('?');
    const encode = (text) => encodeURIComponent(text).replace(/[!'()*]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
    const canonicalQuery = query.split('&').filter(Boolean)
        .map((pair) => pair.split('=').map((part) => encode(decodeURIComponent(part))))
        .sort(([a, x], [b, y]) => (a < b ? -1 : a > b ? 1 : x < y ? -1 : x > y ? 1 : 0))
        .map(([k, v = '']) => `${k}=${v}`).join('&');
    const headers = signed.split(';').map((name) => `${name}:${String(got.headers[name]).trim()}\n`).join('');
    const request = [got.method, path, canonicalQuery, headers, signed, sha(got.body)].join('\n');
    const date = got.headers['x-amz-date'];
    const scope = `${date.slice(0, 8)}/${region}/${service}/aws4_request`;
    const toSign = ['AWS4-HMAC-SHA256', date, scope, sha(request)].join('\n');
    let key = hmac('AWS4' + secretKey, date.slice(0, 8));
    for (const part of [region, service, 'aws4_request']) key = hmac(key, part);
    return { expected: createHmac('sha256', key).update(toSign).digest('hex'), got: /Signature=([0-9a-f]+)/.exec(auth)[1], scope };
}

await check('ai: Http.fetch and Http.stream sign with the host\'s key (sign), from code that never sees it', async () => {
    const doc = await StofDoc.new(`
        fn signed(how: str) -> str {
            const sign = {'aws': Http::secret('aws'), 'region': 'us-east-1', 'service': 'bedrock'};
            const url = '${streamUrl}/signed/model/converse?b=2&a=1';
            if (how == 'stream') {
                const resp = await Http::stream(url, 'post', '{"messages":[]}', timeout = 5s, sign = sign);
                let text = '';
                let chunk = await Http::next(resp);
                while (chunk != null) { text += chunk as str; chunk = await Http::next(resp); }
                return text;
            }
            Http::text(await Http::fetch(url, 'post', '{"messages":[]}', timeout = 5s, sign = sign))
        }`);
    doc.allowHttp(['127.0.0.1']);
    doc.allowPrivateNetwork();
    doc.secret('aws', 'AKIDEXAMPLE:wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY', [`127.0.0.1:${streamServer.address().port}`]);
    for (const how of ['fetch', 'stream']) {
        const got = JSON.parse(await doc.call('signed', how));
        assert(got.headers.authorization.startsWith('AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/'), `${how}: ${got.headers.authorization}`);
        const { expected, got: signature, scope } = awsSignature(got, 'wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY', 'us-east-1', 'bedrock');
        assert(got.headers.authorization.includes(scope) && signature === expected, `${how}: signature ${signature}, expected ${expected}`);
        assert(!JSON.stringify(got).includes('{{stof.secret'), `${how}: no placeholder sent`);
    }
});
await check('ai: a document gives itself keys with Http.secret(name, key, hosts); the host\'s win', async () => {
    const port = streamServer.address().port;
    const doc = await StofDoc.new(`
        fn keys() { Http::secret('own', 'sk-doc', ['127.0.0.1:${port}']); Http::secret('api', 'sk-doc-api', ['127.0.0.1:${port}']); }
        fn send(name: str) -> str { Http::text(await Http::fetch('${streamUrl}/', headers = { 'x-api-key': Http::secret(name) })) }
        fn elsewhere() -> str {
            Http::secret('far', 'sk-far', ['api.example.com']);
            try { await Http::fetch('${streamUrl}/', headers = { 'x-api-key': Http::secret('far') }); 'sent' } catch (e, message) { message }
        }`);
    doc.allowHttp(['127.0.0.1']);
    await doc.call('keys');   // Http (Http.secret too) is there once the host allows it
    doc.secret('api', 'sk-123', [`127.0.0.1:${port}`]);
    seenKeys.length = 0;
    assert(await doc.call('send', 'own') === 'landed' && seenKeys[0] === 'sk-doc', `sent ${seenKeys[0]}`);
    assert(await doc.call('send', 'api') === 'landed' && seenKeys[1] === 'sk-123', `the host's key: ${seenKeys[1]}`);
    const far = String(await doc.call('elsewhere'));
    assert(far.includes("the key 'far' may not go to") && !far.includes('sk-far'), far);
});
await check('ai: doc.procCall gives an id, doc.exit(id) stops it (even before it starts), and its stream closes', async () => {
    const doc = await StofDoc.new(`
        fn forever() -> int {
            const resp = await Http::stream('${streamUrl}/forever');
            let n = 0;
            loop { if (await Http::next(resp, 'sse') == null) break; n += 1; }
            n
        }
        fn spin() -> int { let i = 0; loop { i += 1; } i }
        fn add(a: int, b: int) -> int { a + b }`);
    doc.allowHttp(['127.0.0.1']);
    const proc = doc.procCall('forever');
    assert(typeof proc.id === 'string' && proc.result instanceof Promise, 'an id and a result');
    setTimeout(() => assert(doc.exit(proc.id), 'running'), 200);
    const start = Date.now();
    assert(await proc.result === undefined, 'stopped: undefined');
    assert(Date.now() - start < 2000, 'promptly');
    assert(!doc.exit(proc.id), 'the id is gone once it ends');
    assert(doc.streams.size === 0, 'its stream closed');
    const spin = doc.procCall('spin');
    setTimeout(() => doc.exit(spin.id), 100);
    assert(await spin.result === undefined, 'a busy loop stops too');
    const early = doc.procCall('add', [1, 2]);
    assert(doc.exit(early.id), 'stopped before its first step');
    assert(await early.result === undefined, 'never ran');
    assert(await doc.procCall('add', [1, 2]).result === 3, 'a result');
    assert(await doc.call('add', 1, 2) === 3, 'call is unchanged: the value');
    assert(!doc.exit('nope'), 'unknown id');
});
await check('ai: doc.procCall takes its own time limit in place of the document\'s', async () => {
    const doc = await StofDoc.new(`fn nap() -> int { sleep(150ms); 1 } fn add(a: int, b: int) -> int { a + b }`);
    doc.quiet(true);
    doc.setMaxExecutionTime(50);
    assert(await doc.call('nap').then(() => false, () => true), 'the document limit ends it');
    assert(await doc.procCall('nap', [], { timeout: 10_000 }).result === 1, 'a longer limit');
    assert(await doc.procCall('nap', [], { timeout: null }).result === 1, 'no limit');
    assert(await doc.procCall('nap').result.then(() => false, () => true), 'no options: the document limit');
    assert(await doc.call('nap').then(() => false, () => true), 'the document limit is unchanged');
    doc.setMaxExecutionTime(null);
    assert(await doc.procCall('nap', [], { timeout: 50 }).result.then(() => false, () => true), 'a shorter limit');
    assert(await doc.procCall('add', [1, 2], { timeout: 50 }).result === 3, 'in time');
    let bad = ''; try { await doc.procCall('add', [1, 2], { timeout: -1 }).result; } catch (e) { bad = String(e?.message ?? e); }
    assert(bad.includes('timeout must be'), bad);
});
await check('ai: doc.iterate takes a time limit for each step', async () => {
    const doc = await StofDoc.new(`left: 2
        fn reset() { self.left = 2; }
        fn chunk() -> unknown { sleep(150ms); self.left -= 1; self.left >= 0 ? self.left : null }`);
    doc.quiet(true);
    doc.setMaxExecutionTime(50);
    const all = async (options) => { const out = []; for await (const value of doc.iterate('chunk', [], options)) out.push(value); return out; };
    assert(await all().then(() => false, () => true), 'the document limit ends a slow step');
    doc.setMaxExecutionTime(null); await doc.call('reset'); doc.setMaxExecutionTime(50);
    const values = await all({ timeout: 10_000 });
    assert(values.join() === '1,0', `each step had its own limit: ${values}`);
});
await check('ai: request timeouts and idle keep their units (500ms is half a second)', async () => {
    const doc = await StofDoc.new(`fn f() -> str { try { await Http::fetch('${streamUrl}/slow', timeout = 300ms); 'waited' } catch (e, message) { 'timed out' } }`);
    doc.allowHttp(['127.0.0.1']);
    const start = Date.now();
    const res = await doc.call('f');
    assert(res === 'timed out' && Date.now() - start < 700, `${res} after ${Date.now() - start}ms`);
});
streamServer.close();

await check('ai: doc.aiProvider gives the AiHost library: open, next, close (the package\'s host adapter)', async () => {
    const doc = await StofDoc.new(`
        fn run(name: str) -> list {
            const handle = await AiHost::open(name, {'provider': name, 'model': 'm', 'stream': true, 'request': {'messages': [{'role': 'user', 'content': 'hi'}], 'options': map()}});
            const events = [];
            loop {
                const event = await AiHost::next(handle);
                if (event == null) break;
                events.push_back(event);
            }
            events
        }
        fn first(name: str) -> unknown {
            const handle = await AiHost::open(name, {'model': 'm'});
            const event = await AiHost::next(handle);
            [event.get('type'), AiHost::close(handle), AiHost::close(handle)]
        }
        fn leave_open(name: str) -> unknown {
            const handle = await AiHost::open(name, {'model': 'm'});
            await AiHost::next(handle);
            handle
        }
        fn next_type(handle: unknown) -> str { (await AiHost::next(handle)).get('type') }
        fn close_it(handle: unknown) -> bool { AiHost::close(handle) }
        fn open_then_fail(name: str) {
            const handle = await AiHost::open(name, {'model': 'm'});
            await AiHost::next(handle);
            throw('failed');
        }
        fn failing(name: str) -> str {
            try {
                const handle = await AiHost::open(name, {'model': 'm'});
                await AiHost::next(handle);
                await AiHost::next(handle);
            } catch (e, message) {
                return message;
            }
            'no error'
        }`);
    doc.quiet();
    let seen = null;
    let finished = 0;
    doc.aiProvider('gen', async function* (call) {
        seen = call;
        try {
            yield { type: 'start', id: 'r1', model: call.model };
            await new Promise((resolve) => setTimeout(resolve, 5));
            yield { type: 'text', text: 'hel' };
            yield { type: 'text', text: 'lo' };
            yield { type: 'usage', usage: { input: 3, output: 2 } };
            yield { type: 'stop', stop: 'end' };
        } finally {
            finished += 1;
        }
    });
    doc.aiProvider('list', (call) => [{ type: 'start', id: 'r2', model: call.model }, { type: 'stop', stop: 'end' }]);
    doc.aiProvider('broken', async function* () { yield { type: 'start' }; throw new Error('SDK exploded'); });

    const events = toPlain(await doc.call('run', 'gen'));
    assert(JSON.stringify(events.map((e) => e.type)) === '["start","text","text","usage","stop"]', JSON.stringify(events));
    assert(events[3].usage.input === 3, 'nested values');
    assert(!(seen instanceof Map) && seen.request.messages[0].content === 'hi', 'the provider gets plain objects');
    assert(finished === 1, 'the generator finished');
    assert((await doc.call('run', 'list')).length === 2, 'a list (any iterable) works too');

    const first = await doc.call('first', 'gen');
    assert(JSON.stringify(first) === '["start",true,false]', `close stops it once: ${JSON.stringify(first)}`);
    assert(finished === 2, 'closing ran the generator\'s finally');
    const open = await doc.call('leave_open', 'gen');
    assert(finished === 2 && await doc.call('next_type', open) === 'text', 'open after its call returned, read in a later one');
    assert(await doc.call('close_it', open) === true && finished === 3, 'closed');
    assert(await doc.call('open_then_fail', 'gen').then(() => false, () => true), 'failed');
    assert(finished === 4, 'a call that fails closes its open provider calls');

    assert((await doc.call('failing', 'broken')).includes('SDK exploded'), 'a thrown error reaches the document');
    assert((await doc.call('failing', 'nobody')).includes("there's no AI provider named 'nobody'"), 'an unknown provider');
});

/** A fake MCP server with OAuth: protected resource metadata, an authorization server with registration, and PKCE,
 * redirect, client, and resource checks on the token request. */
function fakeOAuth() {
    const seen = { registered: [], authorized: [], tokens: [], mcp: [] };
    const codes = new Map();
    let base = '';
    const options = { iss: true, metadataIssuer: null };
    const server = http.createServer(async (req, res) => {
        const url = new URL(req.url, base);
        let body = '';
        for await (const chunk of req) body += chunk;
        const json = (status, value, headers = {}) => { res.writeHead(status, { 'content-type': 'application/json', ...headers }); res.end(JSON.stringify(value)); };
        if (url.pathname === '/mcp') {
            seen.mcp.push(req.headers.authorization ?? null);
            if (!['Bearer at-1', 'Bearer at-2'].includes(req.headers.authorization)) {
                return json(401, { error: 'unauthorized' }, { 'www-authenticate': `Bearer resource_metadata="${base}/.well-known/oauth-protected-resource/mcp", scope="files:read"` });
            }
            return json(200, { jsonrpc: '2.0', id: 1, result: { ok: true } });
        }
        if (url.pathname === '/.well-known/oauth-protected-resource/mcp') {
            return json(200, { resource: `${base}/mcp`, authorization_servers: [`${base}/auth`], scopes_supported: ['files:read', 'files:write'] });
        }
        if (url.pathname === '/.well-known/oauth-authorization-server/auth') {
            return json(200, {
                issuer: options.metadataIssuer ?? `${base}/auth`,
                authorization_endpoint: `${base}/auth/authorize`,
                token_endpoint: `${base}/auth/token`,
                registration_endpoint: `${base}/auth/register`,
                code_challenge_methods_supported: ['S256'],
                authorization_response_iss_parameter_supported: options.iss,
            });
        }
        if (url.pathname === '/auth/register') {
            seen.registered.push(JSON.parse(body));
            return json(201, { client_id: 'client-7' });
        }
        if (url.pathname === '/auth/authorize') {
            const p = Object.fromEntries(url.searchParams);
            seen.authorized.push(p);
            const code = `code-${seen.authorized.length}`;
            codes.set(code, p);
            const back = new URL(p.redirect_uri);
            back.searchParams.set('code', code);
            back.searchParams.set('state', options.state ?? p.state);
            if (options.iss) back.searchParams.set('iss', options.answerIssuer ?? `${base}/auth`);
            res.writeHead(302, { location: back.toString() });
            return res.end();
        }
        if (url.pathname === '/auth/token') {
            const p = Object.fromEntries(new URLSearchParams(body));
            seen.tokens.push(p);
            if (p.grant_type === 'authorization_code') {
                const asked = codes.get(p.code);
                const challenge = createHash('sha256').update(p.code_verifier ?? '').digest('base64url');
                if (!asked || asked.code_challenge !== challenge || asked.redirect_uri !== p.redirect_uri || asked.client_id !== p.client_id || p.resource !== asked.resource) {
                    return json(400, { error: 'invalid_grant', error_description: 'PKCE, redirect, client, or resource mismatch' });
                }
                return json(200, { access_token: 'at-1', token_type: 'Bearer', expires_in: 3600, refresh_token: 'rt-1', scope: asked.scope });
            }
            if (p.grant_type === 'refresh_token' && p.refresh_token === 'rt-1') return json(200, { access_token: 'at-2', token_type: 'Bearer', expires_in: 3600 });
            return json(400, { error: 'invalid_grant' });
        }
        json(404, { error: 'not found' });
    });
    return new Promise((resolve) => server.listen(0, '127.0.0.1', () => {
        base = `http://127.0.0.1:${server.address().port}`;
        resolve({ base, seen, options, close: () => server.close() });
    }));
}

/** The browser's part of a login: follow the login URL to its redirect, and give back where it pointed. */
async function browser(url) {
    const response = await fetch(url, { redirect: 'manual' });
    return response.headers.get('location');
}

await check('ai: doc.ai() gives the document the AI package, built in (once; import too)', async () => {
    const doc = await StofDoc.new();
    await doc.ai();
    doc.parse(`
        Ai ai: {}
        #[init] fn mock() { self.ai.provider('test', {'adapter': 'mock', 'script': [{'text': 'built in'}, {'text': 'again'}]}); }
        fn ask() -> str { const response = await self.ai.chat({'model': 'test/m', 'messages': []}); response.get('text') }
    `);
    assert(await doc.call('ask') === 'built in', 'a call with the package');
    await doc.ai();
    doc.parse("import '@formata/ai' as self.again;");
    assert(await doc.call('ask') === 'again', 'still one package (loading or importing it again is skipped)');
    assert(doc.get('again.AiAdapters') == null, 'the import after ai() added nothing');

    const other = await StofDoc.new();
    await other.ai();
    assert(other.get('AiPackage.AiAdapters') != null, 'each document loads it');
});

await check('ai: doc.iterate reads a forwarded stream as it arrives, and closes it when stopped early', async () => {
    const doc = await StofDoc.new();
    await doc.ai();
    let finished = 0;
    doc.aiProvider('local', async function* (call) {
        try {
            yield { type: 'start', id: 'r1', model: call.model };
            yield { type: 'text', text: 'hel' };
            yield { type: 'text', text: 'lo' };
            yield { type: 'stop', stop: 'end' };
        } finally {
            finished += 1;
        }
    });
    doc.parse(`
        Ai ai: {}
        #[init] fn providers() { self.ai.provider('local', {'adapter': 'host'}); }
    `);
    // what the Anthropic SDK sends, answered by a provider the host runs: in the Messages API's own events
    const body = JSON.stringify({ model: 'm', max_tokens: 50, stream: true, messages: [{ role: 'user', content: 'hi' }] });
    const answer = await doc.call('ai.forward', 'anthropic', body, null, 'local');
    assert(answer.get('status') === 200, 'opened');
    let text = '';
    for await (const chunk of doc.iterate('ai.forward_next', [answer.get('stream')], { close: 'ai.forward_close' })) text += chunk;
    assert(text.startsWith('event: message_start\n') && text.includes('"text":"hel"') && text.includes('event: message_stop'), text);
    assert(finished === 1, 'the provider finished');

    const again = await doc.call('ai.forward', 'anthropic', body, null, 'local');
    for await (const chunk of doc.iterate('ai.forward_next', [again.get('stream')], { close: 'ai.forward_close' })) break;
    assert(finished === 2, "stopping early closed the call, and the provider's stream with it");
});

await check('mcp: doc.mcpLogin logs in with OAuth (registration, PKCE, state and issuer checks), and refreshes', async () => {
    const fake = await fakeOAuth();
    try {
        const doc = await StofDoc.new(`fn status() -> int { const resp = await Http::fetch('${fake.base}/mcp', 'post', '{}', null, bearer = Http::secret('docs')); resp.get('status') }`);
        doc.quiet();
        doc.allowHttp(['127.0.0.1']);
        doc.allowPrivateNetwork();
        const login = { server: `${fake.base}/mcp`, secret: 'docs', redirectUri: 'http://127.0.0.1:9999/callback', authorize: browser };
        const tokens = await doc.mcpLogin(login);
        assert(tokens.accessToken === 'at-1' && tokens.refreshToken === 'rt-1' && tokens.clientId === 'client-7', JSON.stringify(tokens));
        assert(tokens.scope === 'files:read' && tokens.resource === `${fake.base}/mcp` && tokens.expiresAt > Date.now(), JSON.stringify(tokens));
        const asked = fake.seen.authorized[0];
        assert(asked.code_challenge_method === 'S256' && asked.resource === `${fake.base}/mcp` && asked.scope === 'files:read', JSON.stringify(asked));
        assert(fake.seen.registered[0].application_type === 'native' && fake.seen.registered[0].token_endpoint_auth_method === 'none', 'a public native client');
        assert(await doc.call('status') === 200 && fake.seen.mcp.at(-1) === 'Bearer at-1', 'the document sends the token');
        const fresh = await doc.mcpRefresh('docs', tokens);
        assert(fresh.accessToken === 'at-2' && fresh.refreshToken === 'rt-1', JSON.stringify(fresh));
        assert(await doc.call('status') === 200 && fake.seen.mcp.at(-1) === 'Bearer at-2', 'and the new one after a refresh');

        fake.options.state = 'forged';
        await rejects(doc.mcpLogin(login), /state doesn't match/);
        fake.options.state = undefined;
        fake.options.answerIssuer = 'https://evil.example';
        await rejects(doc.mcpLogin(login), /answered from 'https:\/\/evil.example'/);
        fake.options.answerIssuer = undefined;
        fake.options.metadataIssuer = 'https://evil.example';
        await rejects(doc.mcpLogin(login), /is for 'https:\/\/evil.example'/);
    } finally {
        fake.close();
    }
});

await check('dispose: later use says so, disposing again is fine, and Symbol.dispose (using) disposes', async () => {
    const doc = await StofDoc.new('a: 1\nfn f() -> int { self.a }');
    doc.lib('App', 'x', () => 1);
    doc.dispose();
    assert(doc.disposed, 'doc.disposed');
    let sync = ''; try { doc.get('a'); } catch (e) { sync = String(e?.message ?? e); }
    assert(/was disposed/.test(sync), `sync: ${sync}`);
    await rejects(doc.call('f'), /was disposed/);
    doc.dispose();
    const scoped = await StofDoc.new('a: 1');
    scoped[Symbol.dispose]();
    assert(scoped.disposed, 'Symbol.dispose');
});

await check('garbage collected: a document whose library functions refer back to it is freed once dropped', async () => {
    // 0.14.0 kept every such document (and its engine memory) for as long as the process ran: the engine held the
    // functions, and the functions held the document
    v8.setFlagsFromString('--expose-gc');
    const gc = vm.runInNewContext('gc');
    const make = async () => {
        const doc = await StofDoc.new('fn f() -> int { App.one() }');
        doc.lib('App', 'one', () => (doc ? 1 : 0));
        doc.allowHttp(['example.com']);
        assert(await doc.call('f') === 1, 'its function works');
        return new WeakRef(doc);
    };
    const docs = [];
    for (let i = 0; i < 20; i++) docs.push(await make());
    for (let i = 0; i < 3; i++) { gc(); await new Promise((resolve) => setTimeout(resolve, 0)); }
    const alive = docs.filter((doc) => doc.deref() !== undefined).length;
    assert(alive === 0, `${alive} of 20 documents were never collected`);
    const kept = await StofDoc.new('fn f() -> int { App.one() }');
    kept.lib('App', 'one', () => 1);
    gc();
    assert(await kept.call('f') === 1, 'a document in use keeps its functions');
});

await check('crash: the call fails, the process lives, the document says it crashed, others work', async () => {
    const doc = await StofDoc.new(doubling);
    doc.setMaxMemory(null);
    await rejects(doc.call('probe'), /crashed/);
    assert(doc.crashed, 'doc.crashed');
    await rejects(doc.call('probe'), /crashed/);
    let sync = ''; try { doc.get('x'); } catch (e) { sync = String(e?.message ?? e); }
    assert(/crashed/.test(sync), 'sync methods say so too');
    doc.dispose();
    const other = await StofDoc.new('fn f() -> int { 42 }');
    assert(await other.call('f') === 42, 'another document');
});

console.log(failed ? `${failed} failed` : 'all ok');
process.exit(failed ? 1 : 0);
