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

// Live checks of @formata/ai against Anthropic's API, from a TypeScript host, with a real key (a few cents a run).
// Build web/dist first (as for tests/js/check.mjs), then from the repo root:
//
//   ANTHROPIC_API_KEY=sk-ant-... node --experimental-strip-types official/ai/live/anthropic.ts
//
// (Node 23.6 and later run .ts files without the flag.) Or paste the key into KEY below, and take it out after.
// MODEL picks the model (claude-sonnet-5-5 by default). Pass a dist folder to check another build.
//
// It loads the package in memory (official/ai zipped as a .pkg, as `stof pkg` makes one), so this is the same path an
// app takes, and checks: a call from the host (a map in, a map out), events streamed to the host, Anthropic's token
// counting, an agent with a tool and hooks, signed thinking sent back across turns, prompt caching, a wrong key, a
// provider the host runs (doc.aiProvider), and doc.exit stopping a streamed answer.

import { readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';

const KEY: string = process.env.ANTHROPIC_API_KEY ?? '';  // or paste it here while you run this
const MODEL: string = process.env.MODEL ?? 'claude-sonnet-5-5';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../../..');
const dist = path.resolve(process.argv[2] ?? path.join(repo, 'web/dist'));
const { StofDoc, initStof, toPlain } = await import(pathToFileURL(path.join(dist, 'doc.js')).href);
await initStof();

if (!KEY) {
    console.error('Set ANTHROPIC_API_KEY (or paste the key into KEY in this file).');
    process.exit(2);
}

type Plain = Record<string, any>;


/*****************************************************************************
 * The package, zipped in memory (stored, no compression).
 *****************************************************************************/

const CRC_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
        let c = n;
        for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        table[n] = c >>> 0;
    }
    return table;
})();

function crc32(bytes: Uint8Array): number {
    let crc = 0xffffffff;
    for (const byte of bytes) crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
}

/** A zip of files (name, bytes), stored. */
function zip(files: [string, Uint8Array][]): Uint8Array {
    const parts: Uint8Array[] = [];
    const central: Uint8Array[] = [];
    let offset = 0;
    for (const [name, data] of files) {
        const nameBytes = new TextEncoder().encode(name);
        const crc = crc32(data);
        const local = new DataView(new ArrayBuffer(30));
        local.setUint32(0, 0x04034b50, true);
        local.setUint16(4, 20, true);
        local.setUint32(14, crc, true);
        local.setUint32(18, data.length, true);
        local.setUint32(22, data.length, true);
        local.setUint16(26, nameBytes.length, true);
        parts.push(new Uint8Array(local.buffer), nameBytes, data);
        const entry = new DataView(new ArrayBuffer(46));
        entry.setUint32(0, 0x02014b50, true);
        entry.setUint16(4, 20, true);
        entry.setUint16(6, 20, true);
        entry.setUint32(16, crc, true);
        entry.setUint32(20, data.length, true);
        entry.setUint32(24, data.length, true);
        entry.setUint16(28, nameBytes.length, true);
        entry.setUint32(42, offset, true);
        central.push(new Uint8Array(entry.buffer), nameBytes);
        offset += 30 + nameBytes.length + data.length;
    }
    const size = central.reduce((total, part) => total + part.length, 0);
    const end = new DataView(new ArrayBuffer(22));
    end.setUint32(0, 0x06054b50, true);
    end.setUint16(8, files.length, true);
    end.setUint16(10, files.length, true);
    end.setUint32(12, size, true);
    end.setUint32(16, offset, true);
    const all = [...parts, ...central, new Uint8Array(end.buffer)];
    const out = new Uint8Array(all.reduce((total, part) => total + part.length, 0));
    let at = 0;
    for (const part of all) { out.set(part, at); at += part.length; }
    return out;
}

/** The package's files, as `stof pkg` would take them (its include list, without the tests). */
function packageFiles(dir: string): [string, Uint8Array][] {
    const include = [/^pkg\.stof$/, /^ai\.stof$/, /^mcp\.stof$/, /^adapters\/[^/]+\.stof$/];
    const out: [string, Uint8Array][] = [];
    const walk = (at: string) => {
        for (const name of readdirSync(at)) {
            const full = path.join(at, name);
            if (statSync(full).isDirectory()) { walk(full); continue; }
            const relative = path.relative(dir, full).split(path.sep).join('/');
            if (include.some((pattern) => pattern.test(relative))) out.push([relative, readFileSync(full)]);
        }
    };
    walk(dir);
    return out;
}


/*****************************************************************************
 * The document.
 *****************************************************************************/

const doc = await StofDoc.new();
doc.quiet(); // the checks report their own errors
doc.parse(zip(packageFiles(path.join(repo, 'official/ai'))), 'pkg');
doc.parse(`
    Ai ai: {}

    #[init]
    fn providers() {
        self.ai.provider('anthropic', {'adapter': 'anthropic', 'key': 'anthropic'});
        self.ai.provider('wrong', {'adapter': 'anthropic', 'key': 'wrong'});
        self.ai.provider('bridge', {'adapter': 'host'});
    }

    watcher: {
        #[ai-event]
        fn forward(ctx: obj, event: map) { Live::event(event); }
    }

    desk: {
        #[tool({'description': 'Look up an order by its number', 'params': {'id': 'the order number'}})]
        fn lookup_order(id: int) -> map {
            Live::looked_up(id);
            {'id': id, 'status': id == 1042 ? 'refunded on Nov 28' : 'shipped on Nov 30'}
        }

        #[ai-approve]
        fn approve(ctx: obj, call: obj) -> unknown {
            Live::approved(call.name);
            null
        }

        #[ai-after]
        fn after(ctx: obj) { Live::usage(ctx.response.usage); }
    }

    fn streamed(request: map) -> map { await self.ai.chat(request, self.watcher) }
    fn agent(request: map) -> map { await self.ai.agent(request, [self.desk, self.watcher]) }
    fn agent_quietly(request: map) -> map { await self.ai.agent(request, self.desk) }
    fn count(request: map) -> int { await self.ai.count(request) }
    fn failing(request: map) -> map {
        try {
            await self.ai.chat(request);
        } catch (error: map) {
            return error;
        }
        {'kind': 'none'}
    }
`);
doc.allowHttp(['api.anthropic.com']);
doc.secret('anthropic', KEY, ['api.anthropic.com']);
doc.secret('wrong', 'sk-ant-api03-not-a-real-key', ['api.anthropic.com']);

// what the document tells the host
let events: Plain[] = [];
const lookups: number[] = [];
const approvals: string[] = [];
const usages: Plain[] = [];
let onText: (() => void) | null = null;
doc.lib('Live', 'event', (event: unknown) => {
    const plain = toPlain(event) as Plain;
    events.push(plain);
    if (plain.type === 'text' && onText) onText();
});
doc.lib('Live', 'looked_up', (id: number) => { lookups.push(id); });
doc.lib('Live', 'approved', (name: string) => { approvals.push(name); });
doc.lib('Live', 'usage', (usage: unknown) => { usages.push(toPlain(usage) as Plain); });

const model = `anthropic/${MODEL}`;
const say = (text: string) => ({ role: 'user', content: text });


/*****************************************************************************
 * The checks.
 *****************************************************************************/

let failed = 0;
async function check(name: string, fn: () => Promise<string | void>) {
    const start = Date.now();
    try {
        const note = await fn();
        console.log(`ok    ${name} (${((Date.now() - start) / 1000).toFixed(1)}s)${note ? `\n      ${note}` : ''}`);
    } catch (error) {
        failed += 1;
        console.log(`FAIL  ${name}\n      ${error instanceof Error ? error.message : String(error)}`);
    }
}
function assert(condition: unknown, message: string): asserts condition {
    if (!condition) throw new Error(message);
}
const show = (value: unknown) => JSON.stringify(value);

await check('a call from the host: a map in, a map out', async () => {
    const response = toPlain(await doc.call('ai.chat', { model, max_tokens: 100, messages: [say('Reply with exactly the word: pong')] })) as Plain;
    assert(/pong/i.test(response.text), `text: ${show(response.text)}`);
    assert(response.stop === 'end', `stop: ${response.stop}`);
    assert(response.provider === 'anthropic', `provider: ${response.provider}`);
    assert(response.usage.input > 0 && response.usage.output > 0, `usage: ${show(response.usage)}`);
    assert(response.message.role === 'assistant' && response.message.content[0].type === 'text', `message: ${show(response.message)}`);
    return `${show(response.text)} from ${response.model}, usage ${show(response.usage)}`;
});

await check('streamed: events reach the host as they arrive', async () => {
    events = [];
    const response = toPlain(await doc.call('streamed', { model, max_tokens: 300, messages: [say('Count from 1 to 20, separated by spaces.')] })) as Plain;
    const types = events.map((event) => event.type);
    const pieces = events.filter((event) => event.type === 'text').map((event) => event.text);
    assert(types[0] === 'start' && types[types.length - 1] === 'stop', `events: ${show(types)}`);
    assert(types.includes('usage'), 'a usage event');
    assert(pieces.length > 1, `in pieces (${pieces.length})`);
    assert(pieces.join('') === response.text, 'the pieces are the response');
    assert(/20/.test(response.text), `text: ${show(response.text)}`);
    return `${pieces.length} text events, ${events.length} in all`;
});

await check("count: Anthropic's token counting endpoint", async () => {
    const counted = await doc.call('count', { model, system: 'Be brief.', messages: [say('How many tokens is this sentence?')] });
    assert(typeof counted === 'number' && counted > 5 && counted < 200, `count: ${counted}`);
    return `${counted} input tokens`;
});

await check('an agent with a tool and hooks', async () => {
    events = [];
    lookups.length = 0; approvals.length = 0; usages.length = 0;
    const run = toPlain(await doc.call('agent', {
        model,
        max_tokens: 1000,
        system: 'You are a support agent for an online store. Use your tools to answer, and keep answers short.',
        messages: [say('Where is my refund for order 1042?')],
    })) as Plain;
    assert(run.stop === 'end', `stop: ${run.stop} ${show(run.error)}`);
    assert(run.turns >= 2, `turns: ${run.turns}`);
    assert(lookups.includes(1042), `the tool ran with the order number: ${show(lookups)}`);
    assert(approvals.includes('lookup_order'), 'the approve hook saw the call');
    assert(usages.length === run.turns, `the after hook saw every turn (${usages.length})`);
    const result = run.messages.flatMap((message: Plain) => Array.isArray(message.content) ? message.content : []).find((part: Plain) => part.type === 'tool_result');
    assert(result && /refunded/.test(result.content), `the result went back: ${show(result)}`);
    assert(/refund/i.test(run.text), `text: ${show(run.text)}`);
    assert(events.some((event) => event.type === 'tool_start') && events.some((event) => event.type === 'tool_end'), 'tool events');
    return `${show(run.text)} (${run.turns} turns, usage ${show(run.usage)})`;
});

await check('thinking goes back signed across turns', async () => {
    const run = toPlain(await doc.call('agent_quietly', {
        model,
        max_tokens: 8000,
        options: { thinking: { type: 'adaptive' } },
        system: 'You are a support agent. Use your tools; never guess an order status.',
        messages: [say('Orders 1042 and 77: which one was refunded, and which shipped later? Check both, then think it through before you answer.')],
    })) as Plain;
    assert(run.stop === 'end', `stop: ${run.stop} ${show(run.error)}`);
    assert(run.turns >= 2, `turns: ${run.turns}`);
    const thinking = run.messages.flatMap((message: Plain) => Array.isArray(message.content) ? message.content : []).filter((part: Plain) => part.type === 'thinking');
    const signed = thinking.filter((part: Plain) => typeof part.signature === 'string' && part.signature.length > 0);
    assert(thinking.length === signed.length, 'every thinking part kept its signature');
    return thinking.length > 0
        ? `${thinking.length} thinking parts, signed, went back with the tool results; usage ${show(run.usage)}`
        : `the model didn't think this time (adaptive), so no thinking went back; usage ${show(run.usage)}`;
});

await check('prompt caching: the second call reads the cache', async () => {
    const rules = Array.from({ length: 120 }, (_, i) => `Rule ${i + 1}: an order placed on day ${i + 1} of the month can be returned within ${30 + (i % 15)} days, unless it is a final sale item, a gift card, or was bought with store credit from promotion number ${1000 + i}.`).join('\n');
    const request = { model, max_tokens: 50, system: `You answer questions about this store's return rules.\n\n${rules}`, options: { cache_control: { type: 'ephemeral' } }, messages: [say('In one sentence: can a gift card be returned?')] };
    const first = toPlain(await doc.call('ai.chat', request)) as Plain;
    const second = toPlain(await doc.call('ai.chat', request)) as Plain;
    assert(first.usage.cache_write > 0 || first.usage.cache_read > 0, `the first call wrote the cache: ${show(first.usage)}`);
    assert(second.usage.cache_read > 0, `the second read it: ${show(second.usage)}`);
    return `first ${show(first.usage)}, second ${show(second.usage)}`;
});

await check('a wrong key is an auth error, and not tried again', async () => {
    const error = toPlain(await doc.call('failing', { model: `wrong/${MODEL}`, max_tokens: 20, messages: [say('hi')] })) as Plain;
    assert(error.kind === 'auth' && error.status === 401 && error.retry === false, show(error));
    return error.message;
});

await check('a provider the host runs (doc.aiProvider), through the hooks', async () => {
    let received: Plain | null = null;
    doc.aiProvider('bridge', async function* (call: Plain) {
        received = call;
        // the host makes the call its own way (here: Anthropic's API, not streamed) and gives common events
        const response = await fetch('https://api.anthropic.com/v1/messages', {
            method: 'POST',
            headers: { 'content-type': 'application/json', 'x-api-key': KEY, 'anthropic-version': '2023-06-01' },
            body: JSON.stringify({ model: call.model, max_tokens: call.request.max_tokens ?? 200, messages: call.request.messages }),
        });
        const body = await response.json() as Plain;
        if (!response.ok) {
            yield { type: 'error', error: { kind: response.status === 401 ? 'auth' : 'server', message: body?.error?.message ?? `HTTP ${response.status}`, retry: response.status >= 500 } };
            return;
        }
        yield { type: 'start', id: body.id, model: body.model };
        for (const block of body.content) {
            if (block.type !== 'text') continue;
            for (const word of block.text.split(/(?<= )/)) yield { type: 'text', text: word };
        }
        yield { type: 'usage', usage: { input: body.usage.input_tokens, output: body.usage.output_tokens } };
        yield { type: 'stop', stop: body.stop_reason === 'max_tokens' ? 'max_tokens' : 'end' };
    });
    events = [];
    const response = toPlain(await doc.call('streamed', { model: `bridge/${MODEL}`, max_tokens: 100, messages: [say('Name three primary colors, comma separated.')] })) as Plain;
    const call = received as Plain | null;
    assert(call !== null && call.model === MODEL && call.stream === true, `the call: ${show(call)}`);
    assert(call.request.messages[0].content.includes('primary colors'), 'the request, plain');
    assert(response.provider === 'bridge' && /red/i.test(response.text), `response: ${show(response.text)}`);
    assert(events.filter((event) => event.type === 'text').length > 1, 'its events reached the event hook');
    assert(response.usage.input > 0, `usage: ${show(response.usage)}`);
    return show(response.text);
});

await check('doc.exit stops a streamed answer part way', async () => {
    events = [];
    const proc = doc.procCall('streamed', [{ model, max_tokens: 4000, messages: [say('Count from 1 to 500, one number per line, with nothing else.')] }], { timeout: null });
    onText = () => { onText = null; setTimeout(() => doc.exit(proc.id), 0); };
    const result = await proc.result;
    onText = null;
    const pieces = events.filter((event) => event.type === 'text').length;
    await new Promise((resolve) => setTimeout(resolve, 500));
    assert(result === undefined, `the result: ${show(result)}`);
    assert(!events.some((event) => event.type === 'stop'), 'it never finished');
    assert(events.filter((event) => event.type === 'text').length === pieces, 'nothing arrived after it stopped');
    return `stopped after ${pieces} text events`;
});

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
