# @formata/ai

Call AI models, run tools, and run agents from Stof. The package is plain Stof, so it works the same in every host
(Rust, the browser, Node, Python). It needs only the host's `Http` library.

- **One format for every provider.** Requests, responses, and stream events have the same shape whatever the
  provider. An adapter translates each wire format: `openai_chat` speaks Chat Completions (OpenAI, and most
  compatible providers and local servers), and `anthropic` speaks Anthropic's Messages API (Claude).
- **An `Ai` type.** Each Ai holds its own providers and settings, and a type that extends it can change any part.
- **Tools are Stof functions.** Add `#[tool]` to a function, and its signature becomes the tool's schema.
- **Hooks control every step.** `#[ai-before]`, `#[ai-after]`, `#[ai-error]`, `#[ai-event]`, `#[ai-approve]`, and
  `#[ai-result]` functions see and change every model call and tool call. That is how a pricing or policy layer
  (Ex. Limitr) caps tokens, routes models, holds and settles budgets, and allows or refuses tools.

```stof
import pkg './official/ai';   // in this repo; `import '@formata/ai'` once it's installed

Ai ai: {}

support: {
    #[tool({'description': 'Look up an order', 'params': {'id': 'the order number'}})]
    async fn order(id: int) -> map { {'id': id, 'status': 'shipped'} }
}

#[main]
fn main() {
    self.ai.provider('openai', {'url': 'https://api.openai.com/v1', 'key': 'openai'});
    using request = new {
        model: 'openai/gpt-4o',
        system: 'You help with orders.',
        messages: [new { role: 'user', content: 'Where is order 1042?' }],
    };
    const run = await self.ai.agent(request, self.support);
    pln(run.text);
}
```

The host allows the provider's host and gives the key. The document never sees the key: `key: 'openai'` names it,
and the host puts it in the request's header for the hosts it allowed it for.

```typescript
doc.allowHttp(['api.openai.com', 'api.anthropic.com']);
doc.secret('openai', process.env.OPENAI_API_KEY, ['api.openai.com']);
doc.secret('anthropic', process.env.ANTHROPIC_API_KEY, ['api.anthropic.com']);
```

```python
doc.allow_http_hosts(['api.openai.com', 'api.anthropic.com'])
doc.secret('openai', os.environ['OPENAI_API_KEY'], ['api.openai.com'])
```

```rust
graph.allow_http_hosts(["api.openai.com"]);
graph.http_secret("openai", &key, ["api.openai.com"]);
```

## Contents

- [The Ai type](#the-ai-type)
- [Providers](#providers)
- [Requests](#requests)
- [Responses and messages](#responses-and-messages)
- [Streaming](#streaming)
- [Tools](#tools)
- [Retries and fallback](#retries-and-fallback)
- [Agents](#agents)
- [Hooks](#hooks)
- [Errors](#errors)
- [Adapters](#adapters)
- [Objects and memory](#objects-and-memory)
- [Files](#files)
- [Tests](#tests)
- [Not yet](#not-yet)

## The Ai type

`Ai` is a type. An Ai holds its own providers and settings, so a document can have more than one, each set up its
own way:

```stof
Ai ai: {}                                        // in a document
Ai careful: { turns: 4, max_result: 10000 }      // with its own settings
const scratch = new Ai {} on self;               // in code (drop it when you're done)
```

| Field | Default | Meaning |
|---|---|---|
| `providers` | `{}` | Providers by name (see Providers) |
| `max_result` | `50000` | The most characters of a tool's result the model sees |
| `turns` | `10` | Model calls in one agent run, unless a request's `limits` say otherwise |
| `tool_calls` | `50` | Tool calls in one agent run, unless a request's `limits` say otherwise |
| `retries` | `2` | Times a call is tried again after an error that says trying again can help, unless a request's `retries` says otherwise |
| `retry_delay` | `500ms` | The wait before the first retry (each after waits twice as long, with jitter) |
| `max_delay` | `30s` | The longest wait before a retry, a server's `retry-after` included |

Functions that use an Ai's providers or settings are called on it: `provider`, `chat`, `stream`, `next`, `close`,
`count`, `run_tools`, and `agent` (Ex. `self.ai.chat(request)`). The rest don't need an instance, so they're static,
called on the type: `<Ai>.hooks(..)`, `<Ai>.tools(..)`, `<Ai>.tool(..)`, `<Ai>.schema_of(..)`, `<Ai>.plain(..)`,
`<Ai>.json(..)`, `<Ai>.parse_json(..)`, `<Ai>.usage(..)`, `<Ai>.estimate(..)`, and `<Ai>.failure(..)`.

**Extending it.** A type that extends `Ai` can replace any function, and the original is still there as
`self.name<Ai>(..)`. Here every provider gets a header, and agent runs stop after 2 turns:

```stof
#[type]
#[extends('Ai')]
HouseAi: {
    int turns: 2

    fn provider(name: str, config: unknown = null) -> obj {
        const provider = self.provider<Ai>(name, config);
        provider.headers = {'x-team': 'support'};
        provider
    }
}

HouseAi ai: {}
```

## Providers

`provider(name, config)` configures a provider on an Ai. A model named `'name/model'` goes to it (the rest of the name is
the model, slashes included: `'local/meta/llama-4'` is the model `meta/llama-4` on the provider `local`). Any number
of providers can be configured at once. A provider with the same name is replaced.

```stof
self.ai.provider('openai', {'url': 'https://api.openai.com/v1', 'key': 'openai'});
self.ai.provider('anthropic', {'adapter': 'anthropic', 'key': 'anthropic'});
self.ai.provider('groq', {'url': 'https://api.groq.com/openai/v1', 'key': 'groq'});
self.ai.provider('local', {'url': 'http://localhost:11434/v1'});                 // Ollama: no key
self.ai.provider('test', {'adapter': 'mock', 'script': [{'text': 'Hi!'}]});       // no network
```

Give `config` as a map. These fields are read:

| Field | Meaning |
|---|---|
| `adapter` | `'openai_chat'` (the default), `'mock'`, the name of another adapter in `<Ai>.adapters`, or an adapter object (see Adapters) |
| `url` | The API's base URL (`openai_chat`: `https://api.openai.com/v1`, `anthropic`: `https://api.anthropic.com`, by default) |
| `key` | The name of a key the host gave (`secret(name, key, hosts)`), sent the way the API wants it (a bearer token, or `x-api-key`). Null for none |
| `headers` | Headers added to every request (a map) |
| `options` | Fields added to every request body (a map), Ex. `{'store': false}` |
| `timeout` | The longest a request may take (Ex. `2min`); a request's own `timeout` wins |
| `idle` | The longest a stream may go without a chunk (Ex. `30s`); a request's own `idle` wins |
| `max_tokens_field` | `openai_chat`: the body field for `max_tokens` (`'max_completion_tokens'` by default; older servers want `'max_tokens'`) |
| `stream_usage` | `openai_chat`: `false` for servers that refuse `stream_options` (then streams have no usage) |
| `version` | `anthropic`: the `anthropic-version` header (`'2026-10-21'` by default) |
| `max_tokens` | `anthropic`: the `max_tokens` to send when a request has none (the API requires it; 4096 by default) |

The provider object stays in the Ai's `providers` (Ex. `self.ai.providers.get('openai')`). Hooks can read its fields as
`ctx.provider`.

## Requests

A request is an object. Every call reads it and doesn't change it, so one request can be sent again.

```stof
using request = new {
    model: 'openai/gpt-4o',
    system: 'Be brief.',
    messages: [
        new { role: 'user', content: 'What is in this picture?' },
    ],
    max_tokens: 500,
    temperature: 0.2,
};
const response = await self.ai.chat(request);
```

| Field | Meaning |
|---|---|
| `model` | `'provider/model'` (required) |
| `system` | The system prompt (text) |
| `messages` | The conversation: objects or maps with a `role` (`'user'`, `'assistant'`, or `'tool'`) and `content` (text, or a list of parts) |
| `tools` | Tools to offer (`<Ai>.tools(..)` or `<Ai>.tool(..)` maps), on top of the handlers' `#[tool]` functions |
| `tool_choice` | `'auto'`, `'none'`, `'required'` (or `'any'`), or a tool's name |
| `parallel` | `false`: the model asks for one tool at a time, and tools run one at a time |
| `max_tokens` | The most tokens the model may answer with |
| `temperature`, `top_p`, `stop` | Sampling settings, and stop text (a string or a list) |
| `options` | Fields added to this request's body (a map), after the provider's `options`. This is how to use what's only in one API: Ex. `{'cache_control': {'type': 'ephemeral'}}` or `{'thinking': {'type': 'adaptive'}}` (Anthropic), `{'reasoning_effort': 'low'}` (OpenAI) |
| `timeout`, `idle` | This request's time limits (see Providers) |
| `meta` | Anything the hooks should know (a map): who the call is for, a trace ID. It's never sent, and hooks get it as given (Ex. a list they add to) |
| `limits` | For `agent`: `turns`, `tool_calls`, and `time` (see Agents) |
| `retries` | Times to try again after an error that says it can help (the Ai's `retries` by default) |
| `fallback` | Models to try, in order, when `model` fails (see Retries and fallback) |

Content parts (maps or objects, by `type`):

| Type | Fields | Notes |
|---|---|---|
| `text` | `text` | |
| `image` | `media` and `data` (base64), or `url` | |
| `tool_call` | `id`, `name`, `args` (a map) | in assistant messages: the model asking for a tool |
| `tool_result` | `id`, `content` (text), `error` (bool) | in tool messages: a tool's result |
| `thinking` | `text`, `signature` | a model's reasoning, when the provider gives it. `anthropic` sends it back with its signature (the API requires it); `openai_chat` doesn't send it (Chat Completions has no place for it) |
| `native` | `format`, `data` | a provider's own block that has no common form (Ex. Anthropic's redacted thinking, server tool calls and results), sent back as it is to that provider and left out for others |

## Responses and messages

`chat(request, handlers)` calls the model and waits for the whole answer. It returns the response:

| Field | Meaning |
|---|---|
| `text` | The answer's text |
| `message` | The answer as an assistant message (`role`, `content` parts), to add to the conversation |
| `tool_calls` | The `tool_call` parts (the same objects as in `message.content`) |
| `stop` | Why the model stopped: `'end'`, `'max_tokens'`, `'tool_use'`, `'filter'`, or what the provider said |
| `usage` | `input`, `output`, `cache_read`, `cache_write`, and `reasoning` tokens |
| `id`, `model`, `provider` | As the provider reported them, and the provider's name |

`usage.input` is the input that wasn't read from a cache, so the whole input is
`input + cache_read + cache_write`, and each count can be priced on its own. `reasoning` is the part of `output`
that was reasoning. An adapter can add counts (`anthropic` adds `cache_write_1h`, the part of `cache_write` cached for an
hour, which is priced apart).

To continue a conversation, add the answer's message and the next user message, and call again:

```stof
request.messages.push_back(response.message);
request.messages.push_back(new { role: 'user', content: 'And in Spanish?' } on request);
const next = await self.ai.chat(request);
```

A response's parent is its call (`response.parent()`), which has the request as it was sent (after the hooks), the
provider, and `data`.

## Streaming

`chat` streams by itself when there are `#[ai-event]` hooks, so they see the answer as it arrives. To read a
stream yourself, use `stream` and `next`:

```stof
const call = await self.ai.stream(request);
loop {
    const event = await self.ai.next(call);
    if (event == null) break;
    if (event.get('type') == 'text') pln(event.get('text'));
}
```

`close(call)` stops reading early. The error hooks run with the kind `'cancelled'`, so anything held for the call
is released.

Events are maps with a `type`:

| Type | Fields | When |
|---|---|---|
| `start` | `id`, `model` | first |
| `text` | `text` | a piece of the answer |
| `thinking` | `text` | a piece of reasoning |
| `thinking_signature` | `signature` | the reasoning's signature (it goes back with it) |
| `tool_call_start` | `id`, `name` | the model began asking for a tool |
| `tool_call_args` | `id`, `delta` | a piece of a tool call's arguments (JSON text) |
| `tool_call` | `id`, `name`, `args` | a whole tool call |
| `part` | `part` | a whole part (Ex. a `native` one) |
| `usage` | `usage` | the call's usage (once, near the end) |
| `stop` | `stop`, `response` | last: the whole response |
| `retry` | `error`, `attempt`, `model`, `wait` | a try failed, and the call tries again after `wait` (see Retries and fallback) |
| `error` | `error` | instead of `stop` (`next` throws it) |

Running tools adds `tool_start` and `tool_end` (`call`), and `agent` adds `turn` (`turn`, `model`) and `finish`
(`stop`, `run`).
Providers add new event types over time, and an adapter skips any it doesn't know.

## Tools

A tool is a Stof function with `#[tool]`. The attribute's value says what the signature can't: the tool's
`description`, each parameter's description (`params`), and optionally another `name` or a whole JSON `schema`.

```stof
#[tool({'description': 'Refund an order', 'params': {'id': 'the order number', 'amount': 'dollars'}})]
fn refund(id: int, amount: float, reason: str = 'requested') -> str { .. }
```

The signature gives the parameters, their types, and which are required (the ones without a default):

| Stof type | JSON schema |
|---|---|
| `str`, `bool` | `string`, `boolean` |
| `int`, `float` | `integer`, `number` |
| units (`ms`, `MB`, `km`, ...) | `number`, with the unit in the description |
| `list`, `set`, tuples | `array` |
| `map`, `obj` | `object` |
| `a \| b` | `anyOf` |
| `ver` | `string` (a semantic version) |
| `unknown` | anything |
| a type by name (Ex. `Order`) | `object` |

`<Ai>.tools(obj)` gives the `#[tool]` functions on an object (or a list of objects) as tool maps (`name`,
`description`, `schema`, and `fn`). `<Ai>.tool(func, config)` makes one from any function. Handler objects passed to
`chat` or `agent` offer their `#[tool]` functions too.

**Running tool calls.** `agent` runs them for you. After `chat`, `run_tools(response)` runs a response's
tool calls and returns the tool message to add after the response's message:

```stof
const response = await self.ai.chat(request, self.support);
if (response.tool_calls.len() > 0) {
    request.messages.push_back(response.message);
    request.messages.push_back(await self.ai.run_tools(response));
}
```

- The model can call only the tools its call offered (after the before hooks), never anything else in the document.
- Arguments go to the function by name and are cast to the parameter types. A required argument that's missing is an
  error result. An optional one left out before one that's given is null (Stof can't skip arguments).
- An async function is awaited. A response's calls run at the same time, unless the request's `parallel` is false.
- The result goes back as text: a string as it is, nothing as empty text, anything else as JSON. It's cut at
  the Ai's `max_result` characters (50,000 by default), with a note saying so.
- A thrown error, a bad argument, an unknown tool, or arguments that aren't JSON become an error result (the message
  only), so the model can try again. They never end the run.
- Each tool result part has `id`, `name`, `args`, `content`, `error`, `time`, and `refused` (when an approve hook
  refused it).

## Retries and fallback

`chat`, `stream`, and every turn of `agent` try again, then fall back, on their own:

```stof
using request = new {
    model: 'anthropic/claude-sonnet-5-5',
    fallback: ['openai/gpt-4o', 'local/llama-4'],
    retries: 3,
    messages: [new { role: 'user', content: 'Summarize this ticket.' }],
};
const response = await self.ai.chat(request);   // response.provider says who answered
```

- **Tried again:** an error whose `retry` is true (rate limits, overloads, server and network errors), up to `retries`
  times. The wait is the server's `retry-after` when it sends one, or else `retry_delay` doubled for each retry before
  it, a random 50% to 100% of that (so many callers don't come back at once), and never more than `max_delay`.
- **On to the next model:** when the retries run out, and at once for errors another model might not hit (`auth`,
  `quota`, `too_long`). Models are tried in the order of `fallback`.
- **The end of it:** a `bad_request` (another model would get the same request), a refusal (`denied`), a `cancelled`
  call, or a failing `hook`. When every model failed, the last error is thrown.
- **Never once something was seen:** after an event reached an `#[ai-event]` hook, an error isn't tried again, so a UI
  never shows an answer twice. (`stream` tries again only while opening.)

Each try is a whole call with its own hooks: its before hooks, then its after or error hooks. So what a hook holds for
a try is settled or released, and a fallback model is checked, priced, and routed by the hooks like any call.
`ctx.attempt` is the try (from 0), `ctx.attempts` the errors before it (each with its `model`), and `ctx.tried` the
model this try is for. Event hooks get a `retry` event (`error`, `attempt`, `model`, `wait`) before each wait. An
agent run keeps the model that answered for the turns after (`run.model`).

## Agents

`agent(request, handlers)` calls the model, runs the tools it asks for, sends the results back, and repeats
until the model stops asking for tools or a limit is reached.

```stof
using request = new {
    model: 'openai/gpt-4o',
    system: 'You handle refunds. Ask before refunding over $100.',
    messages: [new { role: 'user', content: 'Refund order 1042' }],
    limits: {'turns': 8, 'tool_calls': 20, 'time': 2min},
};
const run = await self.ai.agent(request, self.support);
```

The run (made on the request) has:

| Field | Meaning |
|---|---|
| `text` | The last answer's text |
| `messages` | The whole conversation (the request's messages, then each answer and its tool results), to store or continue |
| `usage` | Totals over every call |
| `turns`, `tool_calls` | How many model calls and tool calls it made |
| `stop` | Why it stopped (below) |
| `error` | The error, when it stopped on one (a refusal included) |
| `cancel` | Set to true (Ex. `ctx.run.cancel = true` in a hook) to stop it |
| `data` | A map for the hooks, for the whole run |
| `model` | The model the next turn starts with: the request's, or the fallback that answered last |

`stop` is one of:

- `'end'`: the model is done.
- `'max_tokens'` or `'filter'`: the last answer was cut.
- `'turns'`, `'tool_calls'`, or `'time'`: a limit was reached. The defaults are the Ai's `turns` and `tool_calls`
  (10 and 50), and no time limit (the host's execution time still applies). Each limit is checked before the
  next step. When a turn asks for more tools than the limit allows, none of them run, and each gets an error result.
- `'denied'`: a hook refused a call (`run.error.reason` is its refusal).
- `'cancelled'`: `run.cancel` was set. The open stream closes, and tools that haven't started are skipped.
- `'error'`: the provider or the network failed (`run.error`).

A run that stopped still has everything so far, with a result for every tool call. To go on, call `agent` again
with `messages: run.messages`.

## Hooks

Hooks are attributed functions on handler objects, the way `#[test]` and `#[main]` work. Pass an object, or a list
of objects, as `handlers` to `chat`, `stream`, `agent`, or `count`. Their hooks and `#[tool]`
functions are collected once per call (once per run for an agent).

| Hook | Signature | Runs | Can |
|---|---|---|---|
| `#[ai-before]` | `fn (ctx: obj) -> unknown` | before each model call | change `ctx.request` (`model`, `max_tokens`, `tools`, `messages`, ...); return anything but null to refuse the call |
| `#[ai-after]` | `fn (ctx: obj)` | after a call finished | read `ctx.response` and its `usage`; change the response |
| `#[ai-error]` | `fn (ctx: obj)` | when a call fails, is refused, or is closed | read `ctx.error`; release what a before hook held |
| `#[ai-event]` | `fn (ctx: obj, event: map)` | for each event (the call streams when these exist) | forward events to a host or a UI; set `ctx.run.cancel` |
| `#[ai-approve]` | `fn (ctx: obj, call: obj) -> unknown` | before each tool call | change `call.args`; return anything but null to refuse (the refusal is the model's error result) |
| `#[ai-result]` | `fn (ctx: obj, call: obj)` | after each tool call (and after a refusal) | read `call.content`, `call.error`, `call.time`; change the result |

Hooks run in the order of the objects, then in the order they're written. Any hook can be async. Only an object's
own functions count (a prototype's functions would run with the prototype as `self`, not your object).

`ctx` is the model call:

| Field | Meaning |
|---|---|
| `request` | The request this call sends: a copy before hooks change it, with its own `tools` and `options`. `messages` is the conversation, shared |
| `provider`, `model` | Where it's going (a before hook that changes `request.model` routes the call elsewhere) |
| `response`, `error` | After the call |
| `data` | A map for hooks to share during this call (Ex. a reservation) |
| `run` | The agent's run (`turns`, `usage`, `data`, `cancel`, ...), or null for `chat` |
| `attempt`, `attempts`, `tried` | Which try this is (from 0), the errors before it, and the model it's for (see Retries and fallback) |
| `hooks` | The collected hooks |

What the package promises:

- **Before and after or error come in pairs.** Every call that started its before hooks ends with the after hooks
  (it finished) or the error hooks (it failed, was refused, was closed early, or a hook threw). So a hold made in
  a before hook can always be settled or released. When a before hook refuses or throws, the hooks before it ran,
  and the error hooks run, all of them. An error hook should check whether it holds anything for the call
  (Ex. `ctx.data.get('hold') != null`).
- **A failing before hook fails the call** with the kind `'hook'`, and the error hooks run. An error in any other
  hook is thrown to the caller (a bug in a hook should show).
- **The caller's request isn't changed by hooks.** They change the call's copy.
- **Tools can't be added behind a hook's back.** The model can call only what `ctx.request.tools` offered after the
  before hooks.

**Collect once.** `<Ai>.hooks(handlers)` collects the hooks and tools and returns a map (`before`, `after`, `error`,
`event`, `approve`, `result`, `tools`). Every function that takes handlers takes this map too, so code making many
calls collects them once:

```stof
const hooks = <Ai>.hooks([self.policy, self.ui]);
for (const question in questions) await self.ai.chat(self.request_for(question), hooks);
```

**A meter, the way Limitr connects.** One handler object serves every call, and each call's account rides in its
request's `meta` (Ex. the customer's). It offers only allowed tools, caps `max_tokens` at what's left, holds the room,
settles what was used, releases on errors, and limits a tool (tests/hooks.stof has it working, routing included):

```stof
meter: {
    #[ai-before]
    fn reserve(ctx: obj) -> unknown {
        const account = ctx.request.meta.get('account');
        const left = account.get('left');
        if (left <= 0) return 'out of tokens until the 1st';
        if (ctx.request.max_tokens == null || ctx.request.max_tokens > left) ctx.request.max_tokens = left;
        ctx.request.tools = ctx.request.tools.filter((t: map): bool => t.get('name') != 'admin_tool');
        account.insert('held', account.get('held') + ctx.request.max_tokens);
        ctx.data.insert('hold', ctx.request.max_tokens);
        null
    }

    #[ai-after]
    fn settle(ctx: obj) {
        const account = ctx.request.meta.get('account');
        const usage = ctx.response.usage;
        account.insert('held', account.get('held') - ctx.data.get('hold'));
        account.insert('left', account.get('left') - usage.get('input') - usage.get('cache_read') - usage.get('cache_write') - usage.get('output'));
    }

    #[ai-error]
    fn release(ctx: obj) {
        const hold = ctx.data.get('hold');
        const account = ctx.request.meta.get('account');
        if (hold != null) account.insert('held', account.get('held') - hold);
    }

    #[ai-approve]
    fn limit(ctx: obj, call: obj) -> unknown {
        if (call.name == 'refund' && call.args.get('amount') > 100) return 'refunds over $100 need a person';
        null
    }
}
```

To count a request's input before a call (Ex. in a before hook), `await self.ai.count(request)` gives the adapter's count
when it has one (a provider's counting endpoint), or an estimate (about 4 characters a token).

**Events out to a host.** An event hook calls a host library function, as events reach hosts today:

```stof
#[ai-event]
fn forward(ctx: obj, event: map) { App::emit('ai', <Ai>.plain(event)); }
```

## Errors

`chat` throws an error map, and so do `stream` and `next`. In an agent, the error is `run.error`. The map
has `kind`, `message`, `retry` (whether trying again, or another provider, can help), and `status` (the HTTP status,
when there was one):

```stof
try {
    await self.ai.chat(request);
} catch (error: map) {
    if (error.get('kind') == 'rate_limit') ..
}
```

| Kind | Meaning | Retry |
|---|---|---|
| `auth` | the key is missing or wrong (401, 403) | no |
| `rate_limit` | too many requests (429) | yes |
| `quota` | out of credit (OpenAI's `insufficient_quota`) | no |
| `overloaded` | the provider is busy (503, 529) | yes |
| `server` | the provider failed (5xx), or sent something that isn't JSON | yes |
| `network` | the connection failed, timed out, or the stream was cut off | yes |
| `bad_request` | the request is wrong (400, 404, 422), or no such provider or model | no |
| `too_long` | the input is over the model's context | no |
| `denied` | a before hook refused (`reason` is its refusal) | no |
| `cancelled` | the call was closed early, or the run was cancelled | no |
| `hook` | a before hook threw | no |

## Adapters

An adapter is a type that extends `AiAdapter`, so it can be tested without a network, a new provider is one small
file, and a provider that differs a little from another is a type that extends that one's adapter. Each function
gets the call (`ctx`), with `ctx.request`, `ctx.provider`, `ctx.model`, and `ctx.state` (a map the adapter keeps
across a stream's chunks).

| Function | Gives |
|---|---|
| `request(ctx, stream: bool)` | the HTTP request: a map with `url`, `method`, `headers`, `body` (JSON text), and `bearer` |
| `response(ctx, text: str)` | a whole response's events (a list), ending with `stop` or `error` |
| `event(ctx, sse)` | a streamed server-sent event's events (`sse` is a map: `event`, `data`, `id`), or the last ones when `sse` is null (the body ended) |
| `error(status: int, text: str)` | an error response as an error map (`kind`, `message`, `retry`); `AiAdapter`'s goes by the status alone |
| `count(ctx)` | the request's input tokens, or null (`AiAdapter`'s), so Ai estimates |
| `send(ctx, stream: bool)` | the call's events without HTTP (a provider that answers itself, or one a host bridges), or null (`AiAdapter`'s), so Ai sends `request(..)` over HTTP |

Ai does the rest: hooks, building the response from events, tools, and agents. `<Ai>.adapters` holds an instance of
each by name (`openai_chat`, `anthropic`, and `mock`), for every Ai. A provider's `adapter` names one, or is an instance of your
own. Here a compatible server reports cached input its own way:

```stof
#[type]
#[extends('OpenAIChatAdapter')]
CacheHitAdapter: {
    fn usage(usage: unknown) -> map {
        const counted = self.usage<OpenAIChatAdapter>(usage);
        const hits = usage.get('prompt_cache_hit_tokens') ?? 0;
        counted.insert('input', counted.get('input') - hits);
        counted.insert('cache_read', counted.get('cache_read') + hits);
        counted
    }
}

#[init]
fn adapters() {
    <Ai>.adapters.set('cache_hits', new CacheHitAdapter {} on <Ai>.adapters);
    self.ai.provider('deepseek', {'adapter': 'cache_hits', 'url': 'https://api.deepseek.com', 'key': 'deepseek'});
}
```

**`openai_chat`** (`OpenAIChatAdapter`) speaks Chat Completions. It sends the system prompt, messages (images as `image_url`, tool results
as `tool` messages, with `Error: ` before an error result's text), tools, and settings. It reads text, refusals, tool
calls (built from their streamed pieces), reasoning that compatible servers send (`reasoning_content` or
`reasoning`), and usage (`prompt_tokens` includes cached tokens, so `input` is the rest).

**`anthropic`** (`AnthropicAdapter`) speaks Anthropic's Messages API. It sends the key as `x-api-key` with the
`anthropic-version` header, the system prompt (system messages join it), and messages as alternating turns (tool
results are the user's turn, and consecutive turns of one role are merged). Images go as base64 or URL sources, and
thinking goes back with its signature. Under `2026-10-21` it doesn't send `temperature` or `top_p`, which that version
removed (a request with them is refused). It reads text, thinking and signatures, tool calls (built from their
streamed pieces), and usage (`input_tokens` already leaves out cached input). Blocks it doesn't translate (redacted
thinking, server tools and their results) become `native` parts, sent back unchanged. `count` uses the API's free
token counting endpoint. Errors go by the API's error type: a spend cap or `billing_error` is `quota`, and "prompt is
too long" is `too_long`.

**`mock`** (`MockAdapter`) answers from the provider's `script` instead of the network, for tests, demos, and trying things without a
key. Each call takes the next reply: `text`, `thinking`, `tool_calls` (each a `name`, `args`, and optionally an
`id`), `usage`, and `stop`, or an `error` (a map). Every request it gets is added to the provider's `requests` list,
so a test can check what the hooks changed.

```stof
self.ai.provider('test', {'adapter': 'mock', 'script': [
    {'tool_calls': [{'name': 'order', 'args': {'id': 1042}}]},
    {'text': 'Order 1042 shipped yesterday.', 'usage': {'input': 120, 'output': 8}},
]});
```

## Objects and memory

Stof objects live until they're dropped. A call makes everything under the request it's given: its call object, the
response, the messages, and an agent's run. Dropping the request drops it all, and `using request = new { .. }`
drops it when the function ends. Stream events, usage, errors, and tool definitions are maps: values, freed by
themselves. Nothing is made on the Ai while calls run (only `provider` adds to it).

Objects the package gets from you (requests, messages, parts) are read with `get`, so a missing field is null, never
an object above it with that name.

## Files

| File | What |
|---|---|
| `pkg.stof` | The package: imports `ai.stof` |
| `ai.stof` | The `Ai` type; imports the adapters, and the tests (with the test profile) |
| `adapters/` | `AiAdapter`, `OpenAIChatAdapter`, `AnthropicAdapter`, and `MockAdapter` (`adapters/mod.stof` imports them) |
| `tests/` | The package's tests (`tests/mod.stof` imports them), and `fixtures/`: recorded responses for the HTTP tests |

## Tests

`tests/` has the package's tests, which run without a network: the mock provider, and the adapters fed recorded
streams and responses. `tests/fixtures/` has recorded responses that `tests/ai.rs` (in the Stof repo) serves over HTTP
from a local server, to check the whole path: the request on the wire, the key in its header, streams split anywhere,
errors, and an agent's tool round trip.

```bash
cargo test --test ai                        # the package's tests, and that they leave no objects behind
cargo test --features http,tokio --test ai  # and the calls over HTTP
stof test ./official/ai                     # the package's tests with the CLI
stof test                                   # in the Stof repo: Stof's tests and the official packages'
```

Each test file is an `Ai` of its own (`Ai HooksTests: {..}`), so its tests call it (`self.chat(..)`) with their own
providers.

## Not yet

These are planned and not in this version:

- **More adapters:** `openai` (the Responses API). Anthropic's citations come back as text without them for now.
- **MCP**: servers' tools, resources, and prompts as tools in a run.
- **Provider extras:** fields an adapter doesn't map (Ex. annotations) aren't kept on the response yet.
