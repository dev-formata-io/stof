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

// Live checks of intents with a real model writing them (Anthropic's API, from a TypeScript host; a few cents a run).
// Build web/dist first (as for tests/js/check.mjs), then from the repo root:
//
//   ANTHROPIC_API_KEY=sk-ant-... node --experimental-strip-types official/ai/live/intent.ts
//
// MODEL picks the model (claude-sonnet-5-5 by default). Each written intent's code is printed, to read.
//
// What only a live run can settle: a real model writes Stof that passes the checks (the signature, examples, checks,
// and the sandbox) from what the intent says and the system prompt alone, and does an intent on every call.

import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { assert, check, finish, loadPackage, repo, show } from './package.ts';

const KEY: string = process.env.ANTHROPIC_API_KEY ?? '';  // or paste it here while you run this
const MODEL: string = process.env.MODEL ?? 'claude-sonnet-5-5';

const dist = path.resolve(process.argv[2] ?? path.join(repo, 'web/dist'));
const { StofDoc, initStof } = await import(pathToFileURL(path.join(dist, 'doc.js')).href);
await initStof();

if (!KEY) {
    console.error('Set ANTHROPIC_API_KEY (or paste the key into KEY in this file).');
    process.exit(2);
}

const doc = await StofDoc.new();
doc.quiet(); // the checks report their own errors
doc.setMaxExecutionTime(10 * 60_000);
loadPackage(doc);
doc.parse(`
    #[intents]
    Ai writer: { intent_model: 'anthropic/${MODEL}' }

    #[init]
    fn providers() { self.writer.provider('anthropic', {'adapter': 'anthropic', 'key': 'anthropic'}); }

    #[examples([(['Ada'], 'Hello, Ada!')])]
    intent fn greet(name: str) -> str { 'A greeting for the name, like "Hello, Ada!"' }

    catalog: { apples: 3, pears: 5, plums: 0 }

    fn price(fruit: str) -> int { fruit == 'apples' ? 2 : 4 }

    fn costs_something(total: fn) {
        assert(total() > 0, 'the fruit costs something');
    }

    #[reads(self.catalog)]
    #[calls(self.price)]
    #[examples([([], 26)])]
    #[checks(self.costs_something)]
    intent fn total() -> int { 'The cost of all the fruit in the catalog: each count times its price.' }

    intent fn checks_median(median: fn) { 'Check that the function returns the median of a list of numbers: throw when it does not.' }

    #[checks(self.checks_median)]
    intent fn median(numbers: list) -> float { 'The median of the numbers (the mean of the middle two for an even count).' }

    #[each]
    intent fn sentiment(text: str) -> str { \`The sentiment of this text, positive or negative: \${text}\` }

    fn source(name: str) -> str { self.writer.intent_source(self.get(name)) }
`);
doc.allowHttp(['api.anthropic.com']);
doc.secret('anthropic', KEY, ['api.anthropic.com']);

const written = async (name: string) => String(await doc.call('source', name));

await check('an intent with an example', async () => {
    const greeting = await doc.call('greet', 'Grace');
    assert(greeting === 'Hello, Grace!', `greet: ${show(greeting)}`);
    assert(await doc.call('greet', 'CJ') === 'Hello, CJ!', 'runs what it wrote');
    return `written:\n${await written('greet')}`;
});

await check('an intent with grants, an example, and a check', async () => {
    const total = await doc.call('total');
    assert(total === 26, `total: ${show(total)}`);
    return `written:\n${await written('total')}`;
});

await check('an intent whose check is an intent', async () => {
    const median = await doc.call('median', [3, 1, 4, 1]);
    assert(median === 2, `median: ${show(median)}`);
    return `written:\n${await written('median')}\n\nits check, written:\n${await written('checks_median')}`;
});

await check('an intent on every call', async () => {
    const good = await doc.call('sentiment', 'I love this, it works great');
    const bad = await doc.call('sentiment', 'This broke on day one and support never answered');
    assert(String(good).toLowerCase().includes('positive') && String(bad).toLowerCase().includes('negative'), `${show(good)}, ${show(bad)}`);
    return `${show(good)}, ${show(bad)}`;
});

finish();
