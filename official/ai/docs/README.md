# @formata/ai guides

Guides to the AI package, by task. The package's [README](../README.md) is the reference: every field, function,
event, and error.

| Guide | What it covers |
|---|---|
| [Getting started](getting-started.md) | Loading the package, a first call with no key, a real provider, streaming, and an agent |
| [Providers](providers.md) | OpenAI, Anthropic, compatible servers and local models, keys, options, retries, and fallback |
| [Tools and agents](tools-and-agents.md) | `#[tool]` functions, running tool calls, agents and their limits, and skills |
| [Intents](intents.md) | Functions declared by what they should do, written by a model in a sandbox and checked by your examples and checks |
| [Hooks](hooks.md) | Metering, budgets, routing, and tool approval around every call (how Limitr connects) |
| [MCP servers](mcp.md) | Remote MCP servers' tools, resources, and prompts, and logging in with OAuth |
| [Hosts](hosts.md) | Calling from TypeScript, Python, and Rust, events to a UI, and providers the host runs |
