# @formata/ai

Call AI models, run tools, and run agents from Stof. The package is plain Stof, so it works the same in every host
(Rust, the browser, Node, Python). It needs only the host's `Http` library.

- **One format for every provider.** Requests, responses, and stream events have the same shape whatever the
  provider. An adapter translates each wire format: `openai_chat` speaks Chat Completions (OpenAI, and most
  compatible providers and local servers), `openai` speaks OpenAI's Responses API, and `anthropic` speaks Anthropic's
  Messages API (Claude).
- **An `Ai` type.** Each Ai holds its own providers and settings, and a type that extends it can change any part.
- **Tools are Stof functions.** Add `#[tool]` to a function, and its signature becomes the tool's schema.
- **MCP servers' tools too.** An `McpServer`'s tools go in a request like any others, through the same hooks.
- **Hooks control every step.** `#[ai-before]`, `#[ai-after]`, `#[ai-error]`, `#[ai-event]`, `#[ai-approve]`, and
  `#[ai-result]` functions see and change every model call and tool call. That is how a pricing or policy layer
  (Ex. Limitr) caps tokens, routes models, holds and settles budgets, and allows or refuses tools.

```stof
import '@formata/ai';   // built in (see Getting the package)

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
and the host puts it in the request's header for the hosts it allowed it for. (The CLI has no host: a document run
there gives its own, Ex. `Http::secret('openai', env('OPENAI_API_KEY'), ['api.openai.com'])`, and a host's key with
the same name wins.)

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

## Getting the package

The package is built into Stof, compiled (`ai.bstf`), so there's nothing to install:

- **Stof code (the CLI, Rust, Python):** `import '@formata/ai';` (or `as self.ai_types`, Ex.), with the Rust crate's
  `ai` feature (in `full`, which the CLI and the Python module use). A file in the package directory
  (`stof/formata/ai.*`, Ex. a pinned version) is used instead, when there is one.
- **TypeScript:** `await doc.ai()` before parsing code that uses it. The package ships with the SDK as a module of its
  own, imported only when `ai()` is first called, so bundlers split it off and browsers load it like any other module.
- **Python:** `doc.ai()`. **Rust:** `graph.load_ai()`.

`doc.ai()` and `load_ai()` put it in the root object `AiPackage`; `import '@formata/ai'` puts it where the import is,
like any package. A document has it once: its types (`Ai`, `McpServer`, ...) are the document's, so loading or
importing it again is skipped. In this repo, `import pkg './official/ai'` uses the source instead.

## Contents

- [Getting the package](#getting-the-package)
- [The Ai type](#the-ai-type)
- [Providers](#providers)
- [Requests](#requests)
- [Responses and messages](#responses-and-messages)
- [Streaming](#streaming)
- [Tools](#tools)
- [Skills](#skills)
- [MCP servers](#mcp-servers)
- [Retries and fallback](#retries-and-fallback)
- [Agents](#agents)
- [Intents](#intents)
- [Hooks](#hooks)
- [Errors](#errors)
- [Adapters](#adapters)
- [Hosts](#hosts)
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
| `intent_model` | `''` | The model intents use when theirs doesn't name one |
| `intents` | `{}` | The intents this Ai wrote (see Intents) |
| `write` | `true` | Whether it writes intents (with false, it only runs what was written) |
| `vocabularies` | `{}` | Vocabularies loaded for exact token counts, by name (see Counting tokens) |
| `token_rules` | `[]` | How models count tokens, over their adapters' rules (see Counting tokens) |

Functions that use an Ai's providers or settings are called on it: `provider`, `chat`, `stream`, `next`, `close`,
`count`, `vocabulary`, `forget_vocabulary`, `count_rules`, `run_tools`, `agent`, `intent`, `build_intents`, `check_intents`, `intent_source`, and `forget_intent` (Ex.
`self.ai.chat(request)`). The rest don't need an instance, so they're static,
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
self.ai.provider('gemini', {'adapter': 'gemini', 'key': 'gemini'});                // Google AI Studio
self.ai.provider('bedrock', {'adapter': 'bedrock', 'key': 'aws', 'region': 'us-west-2'}); // signed (SigV4)
self.ai.provider('vertex', {'adapter': 'vertex', 'key': 'gcp', 'vertex': {'project': 'acme'}}); // Claude on Vertex
self.ai.provider('azure', {'adapter': 'azure', 'key': 'azure', 'resource': 'acme'}); // Azure OpenAI
```

Give `config` as a map. These fields are read:

| Field | Meaning |
|---|---|
| `adapter` | `'openai_chat'` (the default), `'openai'`, `'anthropic'`, `'gemini'`, `'bedrock'`, `'vertex'`, `'azure'`, `'mock'`, `'host'`, the name of another adapter in `<Ai>.adapters`, or an adapter object (see Adapters) |
| `url` | The API's base URL (`openai_chat` and `openai`: `https://api.openai.com/v1`, `anthropic`: `https://api.anthropic.com`, by default) |
| `key` | The name of a key the host gave (`secret(name, key, hosts)`), or the document gave itself (`Http::secret(name, key, hosts)`), sent the way the API wants it (a bearer token, or `x-api-key`). Null for none |
| `headers` | Headers added to every request (a map) |
| `options` | Fields added to every request body (a map), Ex. `{'store': false}` |
| `timeout` | The longest a request may take (Ex. `2min`); a request's own `timeout` wins |
| `idle` | The longest a stream may go without a chunk (Ex. `30s`); a request's own `idle` wins |
| `max_tokens_field` | `openai_chat`: the body field for `max_tokens` (`'max_completion_tokens'` by default; older servers want `'max_tokens'`) |
| `stream_usage` | `openai_chat`: `false` for servers that refuse `stream_options` (then streams have no usage) |
| `store` | `openai`: `true` to have OpenAI keep responses (then reasoning isn't sent back); `false` by default |
| `version` | `anthropic`: the `anthropic-version` header (`'2026-10-21'` by default) |
| `max_tokens` | `anthropic`: the `max_tokens` to send when a request has none (the API requires it; 4096 by default) |
| `count` | `anthropic`: `'api'` to count with the API's counting endpoint (a network call) instead of locally |
| `region` | `bedrock`: the AWS region (`'us-east-1'` by default) |
| `auth` | `bedrock`: `'bearer'` for a Bedrock API key (sent as a bearer token, not signed); `azure`: `'bearer'` for an Entra token instead of `api-key` |
| `vertex` | `gemini` and `vertex`: `{'project': .., 'region': ..}` on Google Cloud's Vertex AI (`'global'` by default); the key is an access token the host keeps fresh |
| `resource` | `azure`: the resource's name, for `https://{resource}.openai.azure.com/openai/v1` |

The provider object stays in the Ai's `providers` (Ex. `self.ai.providers.get('openai')`). Hooks can read its fields as
`ctx.provider`.

**Known providers set themselves up.** A model naming `anthropic` or `openai` (Ex. `'anthropic/claude-sonnet-5-5'`)
when the Ai has no provider by that name configures it the first time: the provider's adapter (`anthropic`, `openai`
for the Responses API, `gemini`, or `bedrock`), and the key of the same name. So a key is all they need:

```stof
Ai ai: {}

#[init]
fn key() { Http::secret('anthropic', env('ANTHROPIC_API_KEY'), ['api.anthropic.com']); }   // or the host's secret(..)

// then any call to 'anthropic/claude-sonnet-5-5'
```

Configure one yourself (`provider('anthropic', {..})`) to change it (Ex. another URL or key name).
`<Ai>.known_providers()` is the list.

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
| `skills` | Skills the model can use (see Skills): `<Ai>.skill(..)` maps |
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
| `text` | `text`, `phase` | `phase` is the message's phase when the provider gives one (`openai`: `'commentary'` or `'final_answer'`), sent back with it |
| `image` | `media` and `data` (base64), or `url` | |
| `tool_call` | `id`, `name`, `args` (a map), `item_id` | in assistant messages: the model asking for a tool (`item_id`: the provider's id for the call's item, when it has one, sent back with it) |
| `tool_result` | `id`, `content` (text), `error` (bool) | in tool messages: a tool's result |
| `thinking` | `text`, `signature` | a model's reasoning, when the provider gives it. `anthropic` sends it back with its signature (the API requires it); `openai_chat` and `openai` don't send it (`openai` sends the reasoning back as its native part) |
| `native` | `format`, `data` | a provider's own block that has no common form (Ex. Anthropic's redacted thinking, server tool calls and results, OpenAI's encrypted reasoning items), sent back as it is to that provider and left out for others |

## Responses and messages

`chat(request, handlers)` calls the model and waits for the whole answer. It returns the response:

| Field | Meaning |
|---|---|
| `text` | The answer's text |
| `message` | The answer as an assistant message (`role`, `content` parts), to add to the conversation |
| `tool_calls` | The `tool_call` parts (the same objects as in `message.content`) |
| `stop` | Why the model stopped: `'end'`, `'max_tokens'`, `'tool_use'`, `'filter'`, or what the provider said |
| `usage` | `input`, `output`, `cache_read`, `cache_write`, and `reasoning` tokens, and `cost` (USD) when the provider reports it (Ex. OpenRouter) |
| `id`, `model`, `provider` | As the provider reported them, and the provider's name |

`usage.input` is the input that wasn't read from a cache, so the whole input is
`input + cache_read + cache_write`, and each count can be priced on its own. `reasoning` is the part of `output`
that was reasoning. An adapter can add counts, priced apart: `anthropic` adds `cache_write_1h` (the part of
`cache_write` cached for an hour) and `openai` adds `cache_write_12h` (the part cached for 12 hours).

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
| `text` | `text`, `phase` | a piece of the answer (a new `phase` starts a new text part) |
| `thinking` | `text` | a piece of reasoning |
| `thinking_signature` | `signature` | the reasoning's signature (it goes back with it) |
| `tool_call_start` | `id`, `name` | the model began asking for a tool |
| `tool_call_args` | `id`, `delta` | a piece of a tool call's arguments (JSON text) |
| `tool_call` | `id`, `name`, `args`, `item_id` | a whole tool call |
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

## MCP servers

`McpServer` is a client for a remote [MCP](https://modelcontextprotocol.io) server over Streamable HTTP. Its tools
work in `chat` and `agent` like #[tool] functions, and its resources and prompts are there to read. Declare one, or
make one:

```stof
McpServer docs: {
    url: 'https://mcp.example.com/mcp'
    key: 'docs'       // a key the host gave with secret('docs', token, ['mcp.example.com']): a bearer token
    prefix: 'docs_'   // before each tool's name, so two servers' tools can't share one
}

#[main]
fn main() {
    using request = new {
        model: 'anthropic/claude-sonnet-5-5',
        messages: [new { role: 'user', content: 'How do refunds work?' }],
        tools: await self.docs.tools(),
    };
    const run = await self.ai.agent(request, self.support); // approve and result hooks see these calls too
    pln(run.text);
}
```

| Field | What |
|---|---|
| `url` | The server's MCP endpoint |
| `key` | The name of a key the host gave, sent as a bearer token (null for none) |
| `headers` | More headers for every request (a map) |
| `timeout` | The longest a request can take (null for no limit) |
| `prefix` | Put before each tool's name in `tools()` |
| `client` | Who this client is (`name`, `version`), sent with every request |
| `max_pages` | The most pages a list reads (100) |

| Function | What |
|---|---|
| `tools()` | The server's tools, for a request's `tools` |
| `call(name, args, tool?)` | Call a tool by its name on the server; returns the whole result |
| `resources()`, `templates()` | The server's resources and resource templates |
| `read(uri)` | A resource's contents (each with `uri`, `mimeType`, and `text` or `blob`) |
| `prompts()`, `prompt(name, args)` | The server's prompts, and one filled in: `description` and `messages` |
| `discover()` | What the server says about itself: `versions`, `capabilities`, `server`, `instructions` |
| `request(method, params, name, headers)` | Any other request (Ex. 'completion/complete'); returns its result |
| `<McpServer>.text(result)` | A tool result as the text a model sees |

**Tools.** `tools()` reads every page of the server's list and gives a tool map for each: `name` (with `prefix`),
`description`, and `schema`, like `<Ai>.tool(..)`'s, plus `remote` (its name on the server), `title`, `annotations`,
`output` (its output schema), and `mcp` (the server). A tool call in a run goes to the server, through the approve and
result hooks like any other. The list isn't kept: call `tools()` when you want it fresh, and keep the list as long as
it suits you.

- What the model sees is the result's text: its text items, embedded text resources, and resource links, one per line,
  with a note for each image, audio, or binary resource it doesn't get (the structured content as JSON when there's
  nothing else). The result is cut at the Ai's `max_result` like any tool's.
- A result with `isError` is an error result for the model, as is a protocol error (Ex. an unknown tool).
- Parameters with an `x-mcp-header` annotation are also sent as `Mcp-Param-{Name}` headers (base64 when they aren't
  plain ASCII), as the spec says. A tool whose annotations aren't valid is left out of `tools()`, with the reason in
  the server's `rejected`. If the server says a call's headers don't match (its tool changed), the tool is read again
  and the call tried once more.
- `call` returns the whole result: `content`, `structuredContent`, and `isError` (a tool's failure is a result, not a
  thrown error).

**Prompts.** `prompt(name, args)` gives the prompt's messages as messages for a request: text parts, image parts,
embedded text resources as text, and anything else as a native part with the format 'mcp' (which adapters leave out).

**Revisions.** It speaks MCP 2026-07-28, which is stateless: every request carries its revision and the client's name
in `_meta` (and in headers). The first request is a `server/discover`. If the server answers with a 400, 404, or 405
that isn't a modern MCP error, or says it only speaks older revisions, it's an older server (2025-11-25 back to
2025-03-26): the `initialize` handshake runs, and the requests after carry its session (`Mcp-Session-Id`) and the
agreed revision. A session the server ended (a 404) is started again once. Which one a server speaks is kept in `era`;
a request that fails before it's known (Ex. a bad key) leaves it unknown, so the next one finds out.

**Errors** are thrown as maps like the Ai's: `kind` (auth, bad_request, server, network), `message`, `retry`,
`status`, and the JSON-RPC `code` and `data` when the server sent an error. A refusal (401, or 403 for a token without
the scopes a call needs) also has `challenge`, the server's WWW-Authenticate Bearer parameters (`resource_metadata`,
`scope`, `error`, ...), and `resource`, the server's URL. A server that asks for more input (elicitation, sampling) is
an error: this client doesn't offer them.

**Logging in (OAuth).** A server that needs a login gets its token from the host, since logging in takes a browser.
The TypeScript and Python documents do the rest: `doc.mcpLogin` (`doc.mcp_login` in Python) follows the MCP
authorization spec. It finds the server's authorization server (from the refusal's `challenge`, or by asking the
server), gets a client id (yours, a Client ID Metadata Document URL, or dynamic registration), sends the user to log in
with PKCE, checks the answer (its state and issuer), trades the code for tokens, and gives the document the access
token as the server's key. Your part is `authorize`: open the login page, and give back the URL the browser was sent
back to.

```stof
McpServer linear: { url: 'https://mcp.linear.app/mcp', key: 'linear' }
```

```ts
const tokens = await doc.mcpLogin({
    server: 'https://mcp.linear.app/mcp',
    secret: 'linear',                                  // the McpServer's key
    redirectUri: 'http://127.0.0.1:8765/callback',
    authorize: async (url) => openBrowserAndWaitForCallback(url),
});
// keep `tokens` (it's secret); later: await doc.mcpRefresh('linear', tokens)
```

```python
tokens = doc.mcp_login('https://mcp.linear.app/mcp', 'linear', 'http://127.0.0.1:8765/callback', open_browser_and_wait)
tokens = doc.mcp_refresh('linear', tokens)
```

It gives the tokens and what refreshing needs (`accessToken`, `refreshToken`, `expiresAt`, `scope`, the token
endpoint, and the client); `mcpRefresh` trades the refresh token for a new access token and gives the document that.
A refusal for missing scopes (a 403 with `error: 'insufficient_scope'`) is a login again with its `challenge` and
the scopes you need. `live/mcp.ts` shows a whole login with a local callback server.

**Not here:** the stdio transport (servers run as local processes), the deprecated HTTP+SSE transport (2024-11-05),
subscriptions (`subscriptions/listen`), and progress and log notifications (they're read and passed over).

## Skills

A skill is instructions for a kind of task (Ex. writing Stof), with any files it points to: the same idea as Claude's
skills. Give a request `skills`, and the model sees each one's name and description in the system prompt, and reads
the ones a task calls for with the `read_skill` tool, so a skill costs tokens only when it's used. Use it with
`agent`, which runs the tool calls (a `chat` call that reads a skill stops with `tool_use`, like any tool call).

```stof
using request = new {
    model: 'anthropic/claude-sonnet-5-5',
    messages: [new { role: 'user', content: 'Write a Stof config for a rate limiter.' }],
    skills: [<Ai>.skill(fs::read_string('skills/stof/SKILL.md'), {
        'references/libs/Std.md': fs::read_string('skills/stof/references/libs/Std.md'),
    })],
};
const run = await self.ai.agent(request);
```

- `<Ai>.skill(text, files)` makes a skill from a SKILL.md: `name` and `description` from its front matter (the YAML
  between `---` lines), `content` (the rest), and `files` (its other files by path, which `read_skill` reads too).
  A skill can also be a map you make: `{'name': .., 'description': .., 'content': .., 'files': {..}}`, Ex. from a
  host (`doc.call('ai.agent', {.., skills: [...]})`).
- A skill with `inline: true` is in the system prompt whole instead (Ex. a short house style every answer needs).
- `read_skill` calls go through the approve and result hooks like any tool call.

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

## Intents

An intent is a function declared by what it should do. Stof gives it to the document's intent executor, and an `Ai`
is one: the first time the intent is called, the Ai's model writes it in Stof; every call after runs what it wrote,
with no model.

```stof
import '@formata/ai';

#[intents]
Ai writer: { intent_model: 'anthropic/claude-sonnet-5-5' }

#[init]
fn key() { Http::secret('anthropic', env('ANTHROPIC_API_KEY'), ['api.anthropic.com']); }   // or the host's secret(..)

#[examples([([10], 100), ([50], 400)])]
intent fn price(seats: int) -> int {
    'The monthly price for this many seats: $10 each, 20% off at 50 or more.'
}

#[main]
fn main() {
    pln(self.price(5));     // written now
    pln(self.price(80));    // runs what was written
}
```

**What Stof does:** `intent fn` is a function with an `#[intent]` attribute, whose body works out the intent's text
(the body you wrote, on each call, with `self` and its parameters) and calls `intent(this, text, [seats])`. That finds
the executor (the intent's `#[ai(obj)]`, else the one object declared with `#[intents]`) and calls its
`intent(func, text, args)`. Any object with that function is an executor; with none, an intent gives null. See
`Std::intent`.

**Written once, in a sandbox, checked.** The Ai's model writes the function with a `define` tool (and tries it with
`attempt`), as many times as it takes: what it defines is parsed as untrusted (declarations only), must have the
intent's signature, and is sealed and confined (see The sandbox, below). Then the intent's
examples run, then its checks, and all of them must pass before it's kept. The written code stays in the document
(`writer.intents`), and is written again only when the intent changes: its text, signature, or attributes.

```stof
catalog: { apples: 3, pears: 5 }

fn price(fruit: str) -> int { fruit == 'apples' ? 2 : 4 }

fn costs_something(total: fn) {
    assert(total() > 0, 'the fruit costs something');
}

#[reads(self.catalog)]            // self.catalog to its code
#[calls(self.price)]              // self.price(..) to its code
#[examples([([], 26)])]           // must give these
#[checks(self.costs_something)]   // must pass (each is given the written function)
intent fn total() -> int { 'The cost of all the fruit in the catalog: each count times its price.' }
```

| Attribute | Default | What |
|---|---|---|
| `#[each]` | | A model does it on every call (below), instead of writing it once |
| `#[examples([([args], result), ..])]` | none | Arguments and the results they must give |
| `#[checks(fn or list)]` | none | Functions given the written function, which throw when it's wrong. A check can be an intent too |
| `#[reads(obj or list)]` | none | Objects its code may read (not change), as `self.<name>` |
| `#[writes(obj or list)]` | none | Objects its code may read and change (everything under them too), as `self.<name>`. Ex. `#[writes(root)]` to change the document's root |
| `#[trusted]` | | No sandbox: its code is parsed as the document's own and runs with everything the document has (still checked by its examples and checks) |
| `#[calls(fn, obj, or a list)]` | none | Functions its code may call, as `self.<name>(..)`, or objects whose functions it may call (and fields read), as `self.<obj>.<name>(..)`. They run outside the sandbox, as themselves |
| `#[libs([..])]` | the pure ones | Libraries its code may use besides the pure ones (Std, Str, Num, List, Map, Set, Tup, Time, Ver, Obj), Ex. `['Http']` or a host's library; `'all'` for any library the document has (for development) |
| `#[hosts([..])]` | none | Hosts its code may reach with `Http` (add `'Http'` to `libs` too) |
| `#[time(..)]` | `1s` | The longest one call of its code may run |
| `#[model('..')]` | the Ai's `intent_model` | The model that writes it (or does it, with `#[each]`) |
| `#[tools(obj or list)]` | none | Objects whose `#[tool]` functions its model may use |
| `#[handlers(obj or list)]` | none | Hooks for its model's calls (Ex. a meter: an intent's model calls go through hooks like any) |
| `#[skills([..])]` | none | Skills for its model (Ex. the Stof skill) |
| `#[turns(..)]` | `12` | Model calls to write it |
| `#[intent_with(obj)]` | none | Defaults for any of these, from an object's fields (Ex. an instance of a type with your house defaults) |
| `#[ai(obj)]` | the `#[intents]` object | Its executor |

An intent's code that's given a function (a parameter of type `fn`, Ex. a check given the code it checks) calls it
through a gate, `self.call_given(f, [args])`, since the function is outside its sandbox.

**The sandbox.** What a model writes for an intent can do nothing the intent doesn't grant:

- **Its own object:** its function, and helpers it writes next to it. It can't reach anything else in the document
  (a path to anything else finds nothing), and it changes only its own object.
- **Reads:** the objects in `#[reads]` (and `#[calls]` objects), read only, as fields of its own object
  (`self.catalog`).
- **Writes:** the objects in `#[writes]`, which it may read and change (and everything under them), as fields of its
  own object too (`#[writes(root)]` is `self.root`). Grant what you'd let a stranger change.
- **Calls:** the functions in `#[calls]` (and every function in a `#[calls]` object: its own, its type's, and its
  children's) are its only way to do anything else, and the only way it changes the document. They run unconfined,
  as themselves, so grant what you'd let a stranger call.
- **Libraries:** the pure ones always (Std, Str, Num, List, Map, Set, Tup, Time, Ver, Obj: no network, files, or
  environment), plus `#[libs]`. Even with `Std`, it can't read the environment or exit. `#[libs('all')]` allows any
  library the document has, the host's included: for development; list them for production.
- **Network:** none, unless `#[hosts([..])]` lists hosts (and `Http` is in its libraries). The document's own allowlist
  still applies.
- **Time:** `#[time(..)]` per call (1s by default), wall-clock from entering.

It's a sealed, confined part (see `Std::seal`), parsed as untrusted (declarations only: nothing runs while it's
parsed), and removable, so it's dropped when it's written again or forgotten. Seals aren't stored in a document, so
code written for an intent in a saved document is sealed again, with its intent's grants, before it runs.

With `#[trusted]`, there's no sandbox: the code is parsed as the document's own, isn't sealed, and runs with
everything the document has (any path, library, and host the document allows). Its examples and checks still have
to pass. For code you'd write yourself (Ex. changing the document as a whole); a sandbox with `#[writes]` is the
narrower grant.

```stof
#[intents] Ai writer: { intent_model: 'anthropic/claude-sonnet-5-5' }

#[writes(root)]
intent fn clean() { 'combine first and last into a name field, and remove the first and last fields' }
```

**What the model sees.** Writing an intent is an agent run (through the intent's `#[handlers]`, like any call). Its
system prompt is a short guide to writing Stof well (`<Intent>.system()`: the language, its rules that trip people up,
and the pure libraries' functions; there are no docs to send, since production builds don't have them). Its message is
the task (`Intent.prompt()`): the signature, the intent's text, the examples, the checks' names, where it runs (the
path of the object the intent is declared on, and that `self` is the code's own object, not that one), what it may
read and change (as JSON) and call (as signatures), each with its path in the document, and its libraries, with the
signatures of any beyond the pure ones (`Std::lib_funcs`).
Its tools are `define` (the code: checked, sandboxed, and run against the examples and checks) and `attempt` (runs
the last code with arguments it picks), plus the intent's `#[tools]`, and its `#[skills]` if any.

**Writing ahead, and not at all.** `writer.build_intents()` writes every intent the Ai runs that isn't written yet,
without running them: call it from a `#[load]` function, and they're written when the document loads (`doc.load()`,
or `stof run`, which loads first). Then an Ai with `write: false` only runs what was written (an intent that isn't
written for what it says now is an `intent` error), so a document can be built in CI and shipped with no model at
runtime. `writer.check_intents()` checks what was written against the intents' examples and checks again (Ex. from a
`#[test]`).

```stof
#[load]
fn intents() { await self.writer.build_intents(); }

#[test]
fn intents_pass() { self.writer.check_intents(); }
```

`writer.intent_source(func)` is the code a model wrote for an intent (null until it's written), and
`writer.forget_intent(func)` drops it, so the next call writes it again (Ex. after a check it uses changed: checks are
named, not hashed). When the model stops before its checks pass, the call throws an `intent` error and nothing is
kept. When an intent's text changes, it's written again for the new text, so text that differs on every call (Ex. it
uses an argument) is written on every call: that's what `#[each]` is for.

**Every call.** With `#[each]`, there's nothing to write: a model does the intent on every call, with its text
(worked out with this call's arguments) as the prompt, the intent's `calls` and `tools` as tools, and its `reads` as
JSON. Its answer is the result (text for a `str`, else JSON, cast to the return type by the function):

```stof
#[each]
intent fn reply(ticket: str, tone: str) -> str {
    """Reply to this support ticket in a ${tone} tone, in two sentences or fewer:

    ${ticket}"""
}
```

## Hooks

Hooks are attributed functions on handler objects, the way `#[test]` and `#[main]` work. Pass an object, or a list
of objects, as `handlers` to `chat`, `stream`, `agent`, or `count`. Their hooks and `#[tool]`
functions are collected once per call (once per run for an agent).

| Hook | Signature | Runs | Can |
|---|---|---|---|
| `#[ai-before]` | `fn (ctx: obj) -> unknown` | before each model call | change `ctx.request` (`model`, `max_tokens`, `tools`, `messages`, ...); return anything but null to refuse the call: a reason, or a map with its `message`, `retry_after` (seconds), and `kind` (`'rate_limit'` for a rate limit) |
| `#[ai-after]` | `fn (ctx: obj)` | after a call finished | read `ctx.response` and its `usage`; change the response |
| `#[ai-error]` | `fn (ctx: obj)` | when a call fails, is refused, or is closed | read `ctx.error`; release what a before hook held |
| `#[ai-event]` | `fn (ctx: obj, event: map)` | for each event (the call streams when these exist) | forward events to a host or a UI; set `ctx.run.cancel` |
| `#[ai-approve]` | `fn (ctx: obj, call: obj) -> unknown` | before each tool call | change `call.args`; return anything but null to refuse (the refusal is the model's error result) |
| `#[ai-result]` | `fn (ctx: obj, call: obj)` | after each tool call (and after a refusal) | read `call.content`, `call.error`, `call.time`; change the result |

Hooks run in the order of the objects, then in the order they're written. Any hook can be async. A type's hooks and
tools count for its instances, with the instance as `self` (an instance's own function replaces its type's with the
same name), so a `#[type] Meter` can be every customer's handler: `new Meter { account: ... }`.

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

To count a request's input before a call (Ex. in a before hook), `await self.ai.count(request)` gives its input tokens,
counted here: no network, no key, nothing to pay (see [Counting tokens](#counting-tokens)).

### Forwarding a provider's own requests

`await ai.forward(format, body, handlers, provider, meta, options)` takes a request in a provider's own format (Ex. what the
Anthropic SDK sends) and answers in that format, with the hooks run as for any call: what a router in front of an
app's SDK does. `format` names the adapter that reads and writes it (`'anthropic'`, `'openai'` for the Responses API,
`'openai_chat'` for Chat Completions, or `'gemini'`, whose model and streaming are in its URL: give them in the body
as `model` and `stream`), `body` is the request (JSON
text or a map), the model is the body's on the provider named `provider` (even when its name has a '/', Ex. Groq's
'openai/gpt-oss-120b'; without one, the provider its name has before a '/', else `format`), and `meta` is what the
hooks should know (Ex. the customer, from a header). `options` are request fields the provider's format can't say,
over the body's own: `retries` (Ex. 0 when the app's SDK already retries, so an error isn't retried twice over) and
`fallback` models to try when the model fails. It returns `status` and `body` (the answer, or an error as the API
gives it: a hook's refusal is a 403, so an SDK raises its permission error and doesn't retry), or `stream` when the
body asked to stream: read it with `await ai.forward_next(call)`, which gives server-sent event text to write as it
is, and null once it's over (`ai.forward_close(call)` stops it early, Ex. when the client goes away). The events that
came with the frames it gives (Ex. the usage and the stop with a `[DONE]`) are taken first, so a client that stops at
the last frame it knows has a call that's done, not one it cancels. From a host, `doc.iterate` reads it as it
arrives, and stopping early closes it (its `timeout` is each step's time limit, for a model that pauses to think):

```typescript
const answer = await doc.call('ai.forward', 'anthropic', body, null, null, { customer: 'cus_42' });
if (answer.get('stream')) {
    for await (const chunk of doc.iterate('ai.forward_next', [answer.get('stream')], { close: 'ai.forward_close' })) res.write(chunk);
}
```

```python
for chunk in doc.iterate('ai.forward_next', [answer['stream']], close='ai.forward_close'):
    write(chunk)
```

Results carry `headers` for the answer (its `content-type`, and `retry-after` when an error has a `retry_after`, in
seconds, Ex. a hook's refusal that knows when the customer can try again). A hook's refusal is answered as the
provider's permission error (403), or as its rate limit error (429) when the refusal map's `kind` is `'rate_limit'`:
SDKs retry a 429 on their own after `retry-after`, and leave a 403 to the app. Either way the error is `denied`. `ai.forward_count(format, body, ...)`
answers a token counting request in the format's own shape (Ex. the Anthropic SDK's `countTokens`), counted here.

When the provider speaks the format the request came in and the hooks changed nothing but the model, the request is
sent as it came (with the model) and the provider's answer comes back as it is, every field and event included; the
hooks and usage work the same either way. Otherwise it's translated both ways.

### Counting tokens

`await ai.count(request)` counts a request's input tokens locally, so a gate can check a budget before a call. With
`detail = true` it's a map: `tokens`, `exact` (whether every part was counted exactly), and the parts (`text`,
`tools`, `images`, `framing`, and the `vocabulary` used, if any). Bill with the usage a response reports; count to
decide before.

- **Text** counts exactly when the model's vocabulary is loaded, and is estimated otherwise (`Bpe::estimate`: within a
  few percent of OpenAI's `o200k_base` on code and prose). Stof ships no vocabularies; load one by name with
  `ai.vocabulary(name, blob)` (a tiktoken file, Ex. from the Limitr repo) and free it with `forget_vocabulary(name)`.
  The `openai` adapter uses 'o200k_base' when it's loaded: exactly for the models it's published for (GPT-4o, GPT-4.1,
  GPT-4.5, GPT-5, the o-series, and GPT OSS), and as an estimate for the rest (Ex. GPT-6, whose vocabulary isn't
  published). Claude's vocabulary isn't public, so Claude is estimated.
- **Images** count by their model's rule, from their size: read from the header of a part's `data` (PNG, JPEG, GIF,
  or WebP), or its `width` and `height`. An image with only a `url` counts as the most an image can be under the rule
  (`exact` is false), so a gate errs high rather than low.
- **Rules** come from the adapter (`count_rules(ctx)`), and an Ai's own go over them by model:

```rust
ai.vocabulary('o200k_base', fs.read('vocab/o200k_base.tiktoken'));
ai.count_rules(['gpt-4o*', 'openai/gpt-4.1'], {
    'vocabulary': 'o200k_base',
    'image': {'kind': 'tile', 'base': 85, 'per_tile': 170},
});
ai.count_rules(['anthropic/claude-haiku*'], {'image': {'kind': 'patch', 'size': 28, 'max_edge': 1568, 'max_patches': 1568}});
```

A rule map can have `vocabulary`, `exact` (false for a vocabulary that's close to the model's but not its own: it
counts, and the count is an estimate), `scale` (estimates are multiplied by it), `message` and `request` (the tokens each
message and the request add), and `image`. Later rules win where they overlap; a model name ending in '*' matches
every model it starts. Image rules, by `kind`:

| Kind | Fields | Counts |
|---|---|---|
| `patch` | `size`, `max_edge`, `max_patches`, `multiplier` (1) | `size`-pixel squares after fitting within `max_edge` and then `max_patches`, times `multiplier` |
| `tile` | `base`, `per_tile`, `fit` (2048), `short` (768), `tile` (512) | fit within `fit`, the short side down to `short`, then `base` plus `per_tile` for each `tile` square |
| `flat` | `tokens` | the same for every image |

Adapters' defaults: `anthropic` counts images as Claude's high-resolution tier does (28-pixel patches, a 2576-pixel
long edge, 4784 patches); the others as OpenAI's newest models do (32-pixel patches, up to 30,000, times 1.2). Each is
the higher count when the model isn't known; the Limitr catalog has rules for each model. An adapter can also count
some other way (`count(ctx)`): with the provider's `count: 'api'`, `anthropic` asks the API's counting endpoint (a
network call) instead.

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
| `intent` | an intent wasn't written (its writer stopped before its checks passed), or its answer wasn't its type | no |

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
| `count(ctx)` | the request's input tokens from elsewhere (Ex. a counting endpoint), or null (`AiAdapter`'s), so Ai counts them by `count_rules` |
| `count_rules(ctx)` | how its models count tokens (a map: `vocabulary`, `scale`, `message`, `request`, `image`; see Counting tokens) |
| `decode(body)`, `encode(response)`, `encode_event(state, event)`, `encode_error(error)`, `encode_count(tokens)` | its API's own format, for `forward`: a request body as a common request, and a response, event, error, or token count as the API gives them (`anthropic`, `openai`, `openai_chat`, and `gemini`; `vertex` and `azure` too, through theirs) |
| `send(ctx, stream: bool)` | the call's events without HTTP (a provider that answers itself, or one a host bridges): a list of them all, true when it streams them itself (with `next`), or null (`AiAdapter`'s), so Ai sends `request(..)` over HTTP |
| `next(ctx)` | when `send` gave true: the next events (a list, or one), or null once it's done. An error event, or a thrown error map, fails the call (a thrown message is the kind 'server', not tried again) |
| `close(ctx)` | when `send` gave true: stop the call, when it ends before its events did (closed, cancelled, failed, or done) |

Ai does the rest: hooks, building the response from events, tools, and agents. `<Ai>.adapters` holds an instance of
each by name (`openai_chat`, `openai`, `anthropic`, and `mock`), for every Ai. A provider's `adapter` names one, or is an instance of your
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

**`openai`** (`OpenAIResponsesAdapter`) speaks OpenAI's Responses API, and extends `OpenAIChatAdapter` for what the
two share (errors, tool call arguments, and tool result text). It's stateless: `store` is false, so OpenAI keeps
nothing, and each call sends the whole conversation as input items. Reasoning comes back encrypted
(`include: ['reasoning.encrypted_content']`) as a `native` part holding the whole reasoning item, and goes back in the
same place, as the API requires; its summary (when `options` ask for one, Ex. `{'reasoning': {'summary': 'auto'}}`)
is a `thinking` part to read. Text parts keep each message's `phase`, and tool calls their item's id, so a turn goes
back as it came. The system prompt is `instructions`, `max_tokens` is `max_output_tokens`, tools are flat function
tools, and output items it doesn't translate (Ex. a built-in tool's call) are `native` parts. Usage: `input_tokens`
includes cached input and cache writes, so `input` is the rest. A request's `stop` has no place in this API and isn't
sent; a response cut off at `max_output_tokens` stops with `max_tokens`.

**`anthropic`** (`AnthropicAdapter`) speaks Anthropic's Messages API. It sends the key as `x-api-key` with the
`anthropic-version` header, the system prompt (system messages join it), and messages as alternating turns (tool
results are the user's turn, and consecutive turns of one role are merged). Images go as base64 or URL sources, and
thinking goes back with its signature. Under `2026-10-21` it doesn't send `temperature` or `top_p`, which that version
removed (a request with them is refused). It reads text, thinking and signatures, tool calls (built from their
streamed pieces), and usage (`input_tokens` already leaves out cached input). Blocks it doesn't translate (redacted
thinking, server tools and their results) become `native` parts, sent back unchanged. `count` is local; with the
provider's `count: 'api'` it uses the API's free token counting endpoint. Errors go by the API's error type: a spend cap or `billing_error` is `quota`, and "prompt is
too long" is `too_long`.

**`gemini`** (`GeminiAdapter`) speaks Google's Gemini API (generateContent), on AI Studio (the key as
`x-goog-api-key`) or Vertex AI (a `vertex` config, and a bearer token the host keeps fresh). Thinking comes back as
thinking parts (thought summaries); a function call's thought signature rides on its tool call as `item_id` and goes
back with it, and a tool result is named by the call it answers. Images count as 258 tokens a 768-pixel tile.

**`bedrock`** (`BedrockAdapter`) speaks Amazon Bedrock's Converse API, for every model on Bedrock. Requests are signed
with AWS Signature Version 4 by Http (`sign`), with the host's key (`access key id:secret access key`, and
`:session token` for temporary credentials) never read by the document; a Bedrock API key (`auth: 'bearer'`) goes as
a bearer token instead. Streams are AWS event stream messages (`Http::next(resp, 'aws')`). Images go as their bytes
(Converse takes no image URLs).

**`vertex`** (`VertexAnthropicAdapter`) is Claude on Vertex AI: the `anthropic` adapter at the project's
`rawPredict`, with Vertex's version in the body and a bearer token. **`azure`** (`AzureAdapter`) is Azure OpenAI:
`openai_chat` at the resource's v1 API, with the key as `api-key`.

**`host`** (`HostAdapter`) runs the call in the host's own code (see [Hosts](#hosts)).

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

## Hosts

An app (TypeScript, Python, or Rust) uses the package through its Stof document. Three things make that easy:
calls with plain data, providers the app runs itself, and events sent out to the app.

**Calls from the host.** `chat`, `agent`, and `count` also take the request as a map, which is what JSON from a host
becomes. Then they give the response (or run) back as a map, and everything the call made is dropped when it
returns, so nothing builds up in the document. Handlers stay objects in the document: name one (or give its id), or
call a function of your own that passes them.

```ts
const doc = await StofDoc.new(src);           // src imports the package and declares `Ai ai: {}`
doc.allowHttp(['api.anthropic.com']);
doc.secret('anthropic', process.env.ANTHROPIC_API_KEY, ['api.anthropic.com']);
const response = toPlain(await doc.call('ai.chat', {
    model: 'anthropic/claude-sonnet-5-5',
    messages: [{ role: 'user', content: 'Hello!' }],
}));
console.log(response.text, response.usage);
```

Stof maps come to JavaScript as `Map`; `toPlain` (from `@formata/stof`) turns them into plain objects. In Python,
`doc.call('ai.chat', [request])` gives a dict. A streamed call (`stream` and `next`) is read inside the document,
since its call is an object there; to see events from a host, use an event hook.

**Events to the host.** An `#[ai-event]` hook calls a library function the host added, so the host sees the answer
as it arrives (and the other hooks work the same way: a host function can record usage, or decide a tool call):

```stof
watcher: {
    #[ai-event]
    fn forward(ctx: obj, event: map) { App::event(event); }
}
fn ask(request: map) -> map { await self.ai.chat(request, self.watcher) }
```

```ts
doc.lib('App', 'event', (event) => { const e = toPlain(event); if (e.type === 'text') process.stdout.write(e.text); });
await doc.call('ask', { model: 'anthropic/claude-sonnet-5-5', messages: [{ role: 'user', content: 'Tell me a story.' }] });
```

**Providers the host runs.** For a provider this package has no adapter for, a vendor's SDK, a company proxy, or a
request that needs signing (Ex. AWS SigV4), the host makes the call itself and gives back events in the common format
(see [Streaming](#streaming)), as they arrive. Hooks, tools, retries, fallback, and agents work as with any other
provider. Give the provider `'adapter': 'host'` (and `'host': name` when the host's name differs from the
provider's), and add the host's side:

```ts
doc.aiProvider('bedrock', async function* (call) {
    // call: { provider, model, stream, request }: the request as the hooks left it, plain
    yield { type: 'start', id: 'r1', model: call.model };
    for await (const piece of mySdk.stream(call.request)) yield { type: 'text', text: piece };
    yield { type: 'usage', usage: { input: 120, output: 40 } };
    yield { type: 'stop', stop: 'end' };
});
```

```python
def bedrock(call):
    yield {'type': 'start', 'id': 'r1', 'model': call['model']}
    for piece in my_sdk.stream(call['request']):
        yield {'type': 'text', 'text': piece}
    yield {'type': 'stop', 'stop': 'end'}

doc.ai_provider('bedrock', bedrock)
```

```stof
self.ai.provider('bedrock', {'adapter': 'host'});
```

The provider gets `provider`, `model`, `stream` (whether events are wanted as they arrive), and `request` (`model`,
`system`, `messages`, `tools` as maps with `name`, `description`, and `schema`, `tool_choice`, `max_tokens`,
`temperature`, `top_p`, `stop`, `parallel`, and `options`). It gives events: a generator (async or not), or any
iterable (Ex. a list). An error event (`{type: 'error', error: {kind, message, retry}}`) fails the call as it says,
so `retry: true` lets it be tried again; a thrown error is the kind 'server', not tried again. When the call ends
early (closed, cancelled, or its process stopped with `doc.exit`), the host's generator is closed (its `finally`
runs).

`aiProvider` and `ai_provider` give the document the `AiHost` library, which the `host` adapter calls:
`AiHost.open(name, call)` gives a handle, `AiHost.next(handle)` the next event (null when done), and
`AiHost.close(handle)` stops it. A Rust host (or any other) can add those three library functions itself.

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
| `ai.stof` | The `Ai` type; imports the adapters, `mcp.stof`, and the tests (with the test profile) |
| `mcp.stof` | `McpServer`: an MCP client |
| `intent.stof` | `Intent`: an intent a model wrote, and the workspace it writes it in |
| `ai.bstf` | The package compiled (generated by `stof run project.stof -a ai`): built into the crate and the SDKs |
| `adapters/` | `AiAdapter`, `OpenAIChatAdapter`, `OpenAIResponsesAdapter`, `AnthropicAdapter`, `HostAdapter`, and `MockAdapter` (`adapters/mod.stof` imports them) |
| `tests/` | The package's tests (`tests/mod.stof` imports them), and `fixtures/`: recorded responses for the HTTP tests |
| `live/` | Checks against real APIs and servers (not in the package): `live/anthropic.ts`, `live/openai.ts`, `live/mcp.ts`, `live/intent.ts` |
| `docs/` | Guides: getting started, providers, agents and tools, intents, hooks, MCP, and hosts (not in the package) |

## Tests

`tests/` has the package's tests, which run without a network: the mock provider, and the adapters fed recorded
streams and responses. `tests/fixtures/` has recorded responses that `tests/ai.rs` (in the Stof repo) serves over HTTP
from a local server, to check the whole path: the request on the wire, the key in its header, streams split anywhere,
errors, an agent's tool round trip, and MCP servers (modern and legacy) with their headers.

```bash
cargo test --test ai                        # the package's tests, and that they leave no objects behind
cargo test --features http,tokio --test ai  # and the calls over HTTP
stof test ./official/ai                     # the package's tests with the CLI
stof test                                   # in the Stof repo: Stof's tests and the official packages'
```

Each test file is an `Ai` of its own (`Ai HooksTests: {..}`), so its tests call it (`self.chat(..)`) with their own
providers.

`live/anthropic.ts` checks the package against Anthropic's real API from a TypeScript host, with your key (a few
cents a run): a call from the host, streamed events, token counting, an agent with a tool, signed thinking across
turns, prompt caching, a wrong key, a provider the host runs, and `doc.exit` stopping a stream. Build `web/dist`, then
`ANTHROPIC_API_KEY=... node --experimental-strip-types official/ai/live/anthropic.ts`.

`live/openai.ts` checks both OpenAI adapters (`openai_chat` and `openai`) against OpenAI's real APIs, with your key:
a call from the host, streamed events, an agent with a tool, and a wrong key for each, then the Responses API taking
back encrypted reasoning, phases, and call item ids across turns, and cached input on a repeated prefix.
`OPENAI_API_KEY=... node --experimental-strip-types official/ai/live/openai.ts` (`MODEL` picks the model).

`live/intent.ts` has a real model write intents (with `ANTHROPIC_API_KEY`): one with an example, one with grants, an
example, and a check, one whose check is an intent too, and one on every call, printing the code it wrote.
`node --experimental-strip-types official/ai/live/intent.ts`.

`live/mcp.ts` checks the MCP client against real servers: DeepWiki's public server (no key or login), an agent using
its tools (with `ANTHROPIC_API_KEY`), and a server that needs an OAuth login (with `MCP_OAUTH_SERVER`, logging in
through your browser). `node --experimental-strip-types official/ai/live/mcp.ts`.

## Not yet

These are planned and not in this version:

- **Citations:** Anthropic's citations and OpenAI's annotations come back as text without them for now.
- **OpenAI extras:** stored conversations (`previous_response_id`) aren't used: every call sends the whole
  conversation.
- **MCP extras:** the stdio transport, subscriptions, and progress notifications (see [MCP servers](#mcp-servers)).
- **Provider extras:** fields an adapter doesn't map (Ex. annotations) aren't kept on the response yet.
