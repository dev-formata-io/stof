# HTTP Network Library (Http)
Functions for working with HTTP calls over a system network connection (async fetch, etc.). Off by default: the host opts in with `allow_http()` (Rust, Python) or `doc.allowHttp()` (JS), or allows only some hosts with `allow_http_hosts([...])` / `doc.allowHttp([...])`. Allowing any host means any public host: this machine and private networks (localhost, 10.x, 192.168.x, 169.254.x where cloud metadata services live, `*.internal`, ...) stay off limits, checked on every redirect too, unless the host lists them or calls `allow_private_network()` (Rust, Python) / `doc.allowPrivateNetwork()` (JS). Requires the "http" feature (native builds). The `stof` CLI enables it.

## Thread Pool
This library adds a thread pool in the background for processing HTTP requests, allowing Stof to keep running while requests are executed separately. Asyncronous fetch requests will create a new Stof process, which will wait for the thread pool to execute the request before returning a map with the response data. You can then await this response map when you need it, which significantly increases performance by enabling parallel HTTP requests.

## Streams
`Http::stream` returns as soon as the response's status and headers are in, and `Http::next` reads the body as it arrives: chunks of bytes, or server-sent events (Ex. a model's answer). A slow reader slows the download instead of filling memory, and a stream closes when it ends, with `Http::close`, or with a call that opened it and failed (a call that returns leaves it open for later calls).

## Keys
The host can give a document keys (Ex. API keys) that its code uses but never reads: `Http::secret(name)` is a placeholder, and the host puts the key in its place in a request's headers or `bearer`, only for the hosts it gave that key for (`secret(name, key, hosts)` in every host). A document can give its own keys too, Ex. from the environment when the CLI runs it: `Http::secret(name, key, hosts)`. The host's key with the same name wins.

# Http::blob(response: map) -> blob
Extract the body of this response as bytes.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = Http::blob(resp);
```

# Http::client_error(response: map) -> bool
Was the request a client error? Meaning, is the response 'status' between [400, 499]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert_not(Http::client_error(resp));
```

# Http::close(response: map) -> bool
Stop reading a streamed body (`Http::stream`): the download stops and the connection closes. Returns whether it was still open. A stream also closes once it ends, and with a call that opened it and failed or was stopped.
```rust
const resp = await Http::stream(url);
const first = await Http::next(resp);
Http::close(resp);
```

# async Http::fetch(url: str, method: str = "get", body: str | blob = null, headers: map = null, timeout: seconds = null, query: map = null, bearer: str = null, max: bytes = null, sign: map = null) -> Promise<map>
Make an HTTP request, using the thread pool in the background so that other Stof processes can continue running. `max` is the largest response body it reads (Ex. `10MB`); by default, the call's memory limit (the host's max memory, 256 MB unless it's changed). A larger response isn't read: the response map has an `error` instead (and no status).

`sign` signs the request as sent, with a key the document can't read: `{'aws': Http::secret('aws'), 'region': 'us-east-1', 'service': 'bedrock'}` signs it with AWS Signature Version 4, where the host's key is `access key id:secret access key` (and `:session token` for temporary credentials), given for the service's hosts (Ex. `doc.secret('aws', key, ['bedrock-runtime.us-east-1.amazonaws.com'])`).
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert(Http::text(resp).len() > 100); // response map: status, ok, headers, content_type, bytes
```

# async Http::next(response: map, mode: str = null) -> Promise<blob | map | null>
The next part of a streamed body (`Http::stream`), once it arrives (other processes run meanwhile): a blob of the bytes that came in, or with `mode` 'sse', the next server-sent event as a map (`event`, 'message' when the server named none; `data`, its data lines joined; `id`, the last event ID or null), or with `mode` 'aws', the next AWS event stream message (Ex. Bedrock's) as a map (`event`, its event or exception type; `type`, 'event', 'exception', or 'error'; `data`, its payload as text). Null once the body has ended (or the stream was closed). An error the download hit (too large, `idle` passed, the connection dropped) is thrown, once.
```rust
const resp = await Http::stream(url);
let body = '';
loop {
    const chunk = await Http::next(resp);
    if (chunk == null) break;
    body += chunk as str;
}
```

# Http::parse(response: map, context: obj = self) -> obj
Parse an HTTP response into the context object (also the return value), using the response "Content-Type" header as a Stof format (binary import). Default content type if not found in response headers is "stof". Will throw an error if the format isn't accepted by this graph, or if the body doesn't exist.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = new {};
try Http::parse(resp, body);
catch { /* didn't work out.. */ }
```

# Http::secret(name: str, key: str = null, hosts: list = null) -> str
A placeholder for a key (Ex. an API key), to use in a request's headers or `bearer`. When the request is sent, the key goes in place of the placeholder, but only for the hosts it was given for: a request that carries it anywhere else fails, and it follows redirects only on the same host. Printing, storing, or sending the placeholder anywhere else gives the placeholder.

Hosts give keys with `secret(name, key, hosts)` (`StofDoc.secret`, `Doc.secret`, `Graph::http_secret`), and code never sees them. A document can give its own too, with `key` and `hosts` (Ex. from an environment variable when the CLI runs it): it has the key then, so this is for your own documents. A key the host gave with that name wins (the document's is ignored), so an app can always give its own. A confined sealed part can't give keys.
```rust
const resp = await Http::fetch('https://api.anthropic.com/v1/models', headers = { 'x-api-key': Http::secret('anthropic') });
Http::secret('openai', env('OPENAI_API_KEY'), ['api.openai.com']); // the document's own key
```

# Http::server_error(response: map) -> bool
Was the request a server error? Meaning, is the response 'status' between [500, 599]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert_not(Http::server_error(resp));
```

# Http::size(response: map) -> bytes
Extract the response body size in bytes.
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const mib_body_size = Http::size(resp) as MiB;
```

# async Http::stream(url: str, method: str = "get", body: str | blob = null, headers: map = null, timeout: seconds = null, query: map = null, bearer: str = null, max: bytes = null, idle: seconds = null, sign: map = null) -> Promise<map>
Make an HTTP request whose body is read as it arrives (Ex. a model's answer streamed as server-sent events). It returns once the response's status and headers are in: the same map as `Http::fetch` (`status`, `ok`, `headers`, `content_type`, or `error`), without `bytes`. Read the body with `Http::next`, and stop early with `Http::close`. `max` caps the whole body (by default the call's memory limit), `idle` caps the time between chunks, and `timeout` the whole request. `sign` signs it, as for `Http::fetch`. Any call can read it: it stays open until it's read to its end, closed, or the document goes away, or until the call that opened it fails or is stopped (a call that returns leaves it open for later calls, Ex. `ai.forward`, then `ai.forward_next`).
```rust
const resp = await Http::stream('https://api.example.com/events', 'post', body, headers, idle = 30s);
if (!resp['ok']) throw(resp['status']);
loop {
    const ev = await Http::next(resp, 'sse');
    if (ev == null) break;
    pln(ev['event'], ': ', ev['data']);
}
```

# Http::success(response: map) -> bool
Was the request successful? Meaning, is the response 'status' between [200, 299]?
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
assert(Http::success(resp));
```

# Http::text(response: map) -> str
Extract a UTF-8 text body from this response map (Equivalent to Http::blob(response) as str).
```rust
const resp = await Http::fetch("https://restcountries.com/v3.1/region/europe");
const body = Http::text(resp);
```

