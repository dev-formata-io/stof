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

// Live checks of @formata/ai against OpenAI's APIs (Chat Completions with `openai_chat`, and the Responses API with
// `openai`), from a TypeScript host, with a real key (a few cents a run). Build web/dist first (as for
// tests/js/check.mjs), then from the repo root:
//
//   OPENAI_API_KEY=sk-... node --experimental-strip-types official/ai/live/openai.ts
//
// (Node 23.6 and later run .ts files without the flag.) Or paste the key into KEY below, and take it out after.
// MODEL picks the model (gpt-5.6-terra by default; any current model that reasons works, and the Responses checks
// want one that does). Pass a dist folder to check another build.
//
// What only a live run can settle: OpenAI takes the turn the Responses adapter sends back (encrypted reasoning items,
// message phases, and function call item ids, in order), and how its usage counts cached input.

import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { assert, check, finish, loadPackage, repo, show } from './package.ts';

const KEY: string = process.env.OPENAI_API_KEY ?? '';  // or paste it here while you run this
const MODEL: string = process.env.MODEL ?? 'gpt-5.6-terra';

const dist = path.resolve(process.argv[2] ?? path.join(repo, 'web/dist'));
const { StofDoc, initStof, toPlain } = await import(pathToFileURL(path.join(dist, 'doc.js')).href);
await initStof();

if (!KEY) {
    console.error('Set OPENAI_API_KEY (or paste the key into KEY in this file).');
    process.exit(2);
}

type Plain = Record<string, any>;


/*****************************************************************************
 * The document.
 *****************************************************************************/

const doc = await StofDoc.new();
doc.quiet(); // the checks report their own errors
loadPackage(doc);
doc.parse(`
    Ai ai: {}

    #[init]
    fn providers() {
        self.ai.provider('chat', {'adapter': 'openai_chat', 'key': 'openai'});
        self.ai.provider('responses', {'adapter': 'openai', 'key': 'openai'});
        self.ai.provider('wrong_chat', {'adapter': 'openai_chat', 'key': 'wrong'});
        self.ai.provider('wrong_responses', {'adapter': 'openai', 'key': 'wrong'});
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
    }

    fn streamed(request: map) -> map { await self.ai.chat(request, self.watcher) }
    fn agent(request: map) -> map { await self.ai.agent(request, self.desk) }
    fn failing(request: map) -> map {
        try {
            await self.ai.chat(request);
        } catch (error: map) {
            return error;
        }
        {'kind': 'none'}
    }
`);
doc.allowHttp(['api.openai.com']);
doc.secret('openai', KEY, ['api.openai.com']);
doc.secret('wrong', 'sk-proj-not-a-real-key', ['api.openai.com']);

let events: Plain[] = [];
const lookups: number[] = [];
doc.lib('Live', 'event', (event: unknown) => { events.push(toPlain(event) as Plain); });
doc.lib('Live', 'looked_up', (id: number) => { lookups.push(id); });

const say = (text: string) => ({ role: 'user', content: text });
const parts = (run: Plain): Plain[] => run.messages.flatMap((message: Plain) => Array.isArray(message.content) ? message.content : []);


/*****************************************************************************
 * The checks: each API.
 *****************************************************************************/

for (const [provider, api] of [['chat', 'Chat Completions'], ['responses', 'Responses']]) {
    const model = `${provider}/${MODEL}`;

    await check(`${api}: a call from the host`, async () => {
        const response = toPlain(await doc.call('ai.chat', { model, max_tokens: 1000, messages: [say('Reply with exactly the word: pong')] })) as Plain;
        assert(/pong/i.test(response.text), `text: ${show(response.text)}`);
        assert(response.stop === 'end', `stop: ${response.stop}`);
        assert(response.usage.input > 0 && response.usage.output > 0, `usage: ${show(response.usage)}`);
        return `${show(response.text)} from ${response.model}, usage ${show(response.usage)}`;
    });

    await check(`${api}: streamed to the host`, async () => {
        events = [];
        const response = toPlain(await doc.call('streamed', { model, max_tokens: 2000, messages: [say('Count from 1 to 20, separated by spaces.')] })) as Plain;
        const pieces = events.filter((event) => event.type === 'text').map((event) => event.text);
        assert(events[0]?.type === 'start' && events.at(-1)?.type === 'stop', `events: ${show(events.map((event) => event.type))}`);
        assert(events.some((event) => event.type === 'usage'), 'a usage event (Chat Completions: stream_options.include_usage)');
        assert(pieces.length > 1 && pieces.join('') === response.text, `${pieces.length} pieces, the response's text`);
        return `${pieces.length} text events, usage ${show(response.usage)}`;
    });

    await check(`${api}: an agent with a tool`, async () => {
        lookups.length = 0;
        const run = toPlain(await doc.call('agent', {
            model,
            max_tokens: 2000,
            system: 'You are a support agent for an online store. Use your tools to answer, and keep answers short.',
            messages: [say('Where is my refund for order 1042?')],
        })) as Plain;
        assert(run.stop === 'end', `stop: ${run.stop} ${show(run.error)}`);
        assert(lookups.includes(1042), `the tool ran: ${show(lookups)}`);
        assert(/refund/i.test(run.text), `text: ${show(run.text)}`);
        return `${show(run.text)} (${run.turns} turns, usage ${show(run.usage)})`;
    });

    await check(`${api}: a wrong key is an auth error`, async () => {
        const error = toPlain(await doc.call('failing', { model: `wrong_${provider}/${MODEL}`, max_tokens: 50, messages: [say('hi')] })) as Plain;
        assert(error.kind === 'auth' && error.status === 401 && error.retry === false, show(error));
        return error.message;
    });
}


/*****************************************************************************
 * The Responses API: what goes back.
 *****************************************************************************/

await check('Responses: reasoning, phases, and calls go back as they came', async () => {
    lookups.length = 0;
    const run = toPlain(await doc.call('agent', {
        model: `responses/${MODEL}`,
        max_tokens: 4000,
        options: { reasoning: { effort: 'low', summary: 'auto' } },
        system: 'You are a support agent. Use your tools; never guess an order status.',
        messages: [say('Orders 1042 and 77: which one was refunded, and which shipped later? Check both before you answer.')],
    })) as Plain;
    assert(run.stop === 'end', `stop: ${run.stop} ${show(run.error)}`);
    assert(run.turns >= 2 && lookups.includes(1042) && lookups.includes(77), `turns ${run.turns}, lookups ${show(lookups)}`);
    const all = parts(run);
    const reasoning = all.filter((part) => part.type === 'native' && part.format === 'openai' && part.data?.type === 'reasoning');
    const encrypted = reasoning.filter((part) => typeof part.data.encrypted_content === 'string');
    const calls = all.filter((part) => part.type === 'tool_call');
    const phases = [...new Set(all.filter((part) => part.type === 'text' && part.phase).map((part) => part.phase))];
    assert(encrypted.length === reasoning.length, 'every reasoning item came back encrypted');
    assert(calls.every((part) => typeof part.item_id === 'string'), 'every call kept its item id');
    return `${reasoning.length} reasoning items (sent back), ${calls.length} calls, phases ${show(phases)}, usage ${show(run.usage)}`;
});

await check('Responses: cached input on a repeated prefix', async () => {
    const rules = Array.from({ length: 120 }, (_, i) => `Rule ${i + 1}: an order placed on day ${i + 1} of the month can be returned within ${30 + (i % 15)} days, unless it is a final sale item, a gift card, or was bought with store credit from promotion number ${1000 + i}.`).join('\n');
    const request = { model: `responses/${MODEL}`, max_tokens: 500, system: `You answer questions about this store's return rules.\n\n${rules}`, options: { prompt_cache_key: 'stof-live-check' }, messages: [say('In one sentence: can a gift card be returned?')] };
    const first = toPlain(await doc.call('ai.chat', request)) as Plain;
    await new Promise((resolve) => setTimeout(resolve, 2000));
    const second = toPlain(await doc.call('ai.chat', request)) as Plain;
    assert(second.usage.cache_read > 0, `the second call read the cache: first ${show(first.usage)}, second ${show(second.usage)}`);
    assert(second.usage.input >= 0 && second.usage.input < first.usage.input + first.usage.cache_read, 'input excludes the cached part');
    return `first ${show(first.usage)}, second ${show(second.usage)}`;
});

finish();
