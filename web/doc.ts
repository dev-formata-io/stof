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

// @deno-types="./pkg/stof.d.ts"
import init, { Stof, StofFunc, StofTask, StofSse, stofOutline, stofEdit, stofSign, stofVerify, stofPublicKey, stofGenerateKey } from './pkg/stof.js';
// @deno-types="./pkg/stof.d.ts"
export * from './pkg/stof.js';


/**
 * Auto-initialize Stof WASM for any environment.
 * Detects Node.js vs Browser and loads the WASM file appropriately.
 */
export async function initStof(wasmSource?: string | BufferSource): Promise<unknown> {
    if (StofDoc['initialized']) {
        return StofDoc['initialized'];
    }

    let wasmData: BufferSource | undefined;

    if (wasmSource) {
        // User provided WASM source
        if (typeof wasmSource === 'string') {
            // Check environment using the same detection as auto-load
            // @ts-ignore
            const isDeno = typeof Deno !== 'undefined' && typeof Deno.version !== 'undefined';
            // @ts-ignore
            const isNode = !isDeno && typeof process !== 'undefined' && process.versions != null && process.versions.node != null;

            if (isNode) {
                // It's a file path (Node.js only)
                // @ts-ignore - Node.js module, conditionally imported
                const fs = await import('fs');
                wasmData = fs.readFileSync(wasmSource);
            } else {
                // Browser/Deno: treat string as URL and fetch it
                const response = await fetch(wasmSource);
                wasmData = await response.arrayBuffer();
            }
        } else {
            wasmData = wasmSource;
        }
    } else {
        // Auto-detect environment and load
        // Check for Deno first (it has both process and Deno global)
        // @ts-ignore - Deno global
        const isDeno = typeof Deno !== 'undefined' && typeof Deno.version !== 'undefined';
        
        // Then check for Node.js
        // @ts-ignore - process is Node.js global
        const isNode = !isDeno && typeof process !== 'undefined' && process.versions != null && process.versions.node != null;

        if (isNode) {
            // @ts-ignore - Node.js modules, conditionally imported
            const fs = await import('fs');
            // @ts-ignore
            const { fileURLToPath } = await import('url');
            // @ts-ignore
            const { dirname, join } = await import('path');
            
            const __filename = fileURLToPath(import.meta.url);
            const __dirname = dirname(__filename);
            const wasmPath = join(__dirname, './pkg/stof_bg.wasm');
            wasmData = fs.readFileSync(wasmPath);
        } else {
            // Browser/Deno environment - use fetch with import.meta.url
            const wasmUrl = new URL('./pkg/stof_bg.wasm', import.meta.url);
            const response = await fetch(wasmUrl);
            wasmData = await response.arrayBuffer();
        }
    }

    return await StofDoc.initialize(wasmData);
}


/**
 * Check if Stof WASM is initialized.
 */
export function isStofInitialized(): boolean {
    return StofDoc['initialized'] !== undefined;
}


/**
 * Template function for a document.
 * Stof must be initialized before with `await Doc.initialize()`.
 */
export function stof(strings: TemplateStringsArray, ...values: unknown[]): StofDoc {
    if (!StofDoc['initialized']) {
        throw new Error('Stof not initialized. Call await initStof() first.');
    }
    const doc = new StofDoc();
    let result = '';
    for (let i = 0; i < strings.length; i++) {
        result += strings[i];
        if (i < values.length) result += values[i];
    }
    doc.parse(result);
    return doc;
}


/**
 * Async template function that auto-initializes.
 */
export async function stofAsync(strings: TemplateStringsArray, ...values: unknown[]): Promise<StofDoc> {
    await initStof();
    const doc = new StofDoc();
    let result = '';
    for (let i = 0; i < strings.length; i++) {
        result += strings[i];
        if (i < values.length) result += values[i];
    }
    doc.parse(result);
    return doc;
}


/**
 * Internal mutex for single linear WASM.
 * Prevents race conditions and memory issues.
 */
class WasmMutex {
    private locked = false;
    private waiters: (() => void)[] = [];

    acquire(): Promise<void> {
        if (!this.locked) {
            this.locked = true;
            return Promise.resolve();
        }
        return new Promise<void>((resolve) => {
            this.waiters.push(resolve);
        });
    }

    release(): void {
        if (this.waiters.length > 0) {
            const next = this.waiters.shift()!;
            setTimeout(next, 0); // Resolve on next so frame completes
        } else {
            this.locked = false;
        }
    }
}


/**
 * The engine trapped (Ex. ran out of memory, or an internal error): WebAssembly stopped in the middle of a call,
 * so that document's state can't be trusted. Other documents keep working; this one only throws this error.
 */
function crashedError(reason: string): Error {
    return new Error(`the Stof document crashed (${reason}) and can't be used again: create a new document`);
}

/**
 * The document's engine, with every call into WebAssembly checked: a trap marks the document crashed and throws
 * an error saying so (instead of "busy" forever, since the trap left it mid-call), and so does every later call.
 */
function guardStof(stof: Stof, doc: { crashed: string | null }): Stof {
    const guarded = new Map<PropertyKey, unknown>();
    return new Proxy(stof, {
        get(target, prop, receiver) {
            const value = Reflect.get(target, prop, receiver);
            if (typeof value !== 'function') return value;
            let fn = guarded.get(prop) as Function | undefined;
            if (!fn) {
                fn = function (...args: unknown[]) {
                    if (doc.crashed !== null) {
                        if (prop === 'free') return; // disposing a crashed document is fine
                        throw crashedError(doc.crashed);
                    }
                    try {
                        return (value as Function).apply(target, args);
                    } catch (error) {
                        if (error instanceof WebAssembly.RuntimeError) {
                            doc.crashed = error.message;
                            throw crashedError(error.message);
                        }
                        throw error;
                    }
                };
                guarded.set(prop, fn);
            }
            return fn;
        },
    });
}

/** Yield to the event loop's macrotask queue, so host promises and timers run. */
function yieldToEventLoop(): Promise<void> {
    if (typeof setTimeout !== 'function') return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, 0));
}


type StofHeaders = Map<string, unknown> | Record<string, unknown> | null | undefined;

/**
 * Is this URL's host allowed (any host when there's no list)?
 * An entry is a host name (any port, Ex. "api.example.com") or a host and port ("localhost:8080").
 */
function hostAllowed(url: URL, allowed: Set<string> | null): boolean {
    if (!allowed) return true;
    const host = url.hostname.toLowerCase();
    const port = url.port || (url.protocol === 'https:' ? '443' : url.protocol === 'http:' ? '80' : '');
    return allowed.has(host) || allowed.has(`${host}:${port}`);
}

/**
 * Is this IPv4 address (four numbers) on this machine, a private network, or link-local (cloud metadata)?
 */
function privateIPv4(parts: number[]): boolean {
    const [a, b, c] = parts;
    return a === 0 || a === 10 || a === 127 || a >= 224                 // this network, private, loopback, multicast/reserved
        || (a === 169 && b === 254) || (a === 172 && b >= 16 && b < 32) // link-local, private
        || (a === 192 && b === 168) || (a === 100 && b >= 64 && b < 128) // private, carrier-grade NAT
        || (a === 192 && b === 0 && c === 0);                           // IETF protocol assignments
}

/**
 * Is this URL host (as the URL parser writes it: dotted IPv4, bracketed IPv6, or a name) on this machine or a
 * private network? Names are checked as written (`localhost`, `*.local`, `*.internal`, `metadata`, ...): what a
 * name resolves to can't be checked from JavaScript, so a host that must be sure lists the hosts it allows.
 */
function privateHost(host: string): boolean {
    host = host.toLowerCase().replace(/\.$/, '');
    const v4 = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(host);
    if (v4) return privateIPv4(v4.slice(1).map(Number));
    if (host.startsWith('[')) {
        const groups = ipv6Groups(host.slice(1, -1));
        if (!groups) return true; // unreadable: refuse
        if (groups.slice(0, 5).every((g) => g === 0) && groups[5] === 0xffff) {
            return privateIPv4([groups[6] >> 8, groups[6] & 0xff, groups[7] >> 8, groups[7] & 0xff]); // ::ffff:a.b.c.d
        }
        const first = groups[0];
        return groups.every((g, i) => g === (i === 7 ? 1 : 0)) // ::1
            || groups.every((g) => g === 0)                      // ::
            || (first & 0xfe00) === 0xfc00                       // unique local
            || (first & 0xffc0) === 0xfe80;                      // link-local
    }
    return host === 'localhost' || host === 'metadata' || host === 'internal'
        || host.endsWith('.localhost') || host.endsWith('.local') || host.endsWith('.internal');
}

/** The eight 16-bit groups of an IPv6 address (the URL parser writes it in hex, without an IPv4 tail). */
function ipv6Groups(address: string): number[] | null {
    const [head, tail] = address.includes('::') ? address.split('::') : [address, null];
    const parse = (part: string) => (part ? part.split(':').map((g) => parseInt(g, 16)) : []);
    const left = parse(head);
    const right = tail === null ? [] : parse(tail);
    const groups = tail === null ? left : [...left, ...new Array(8 - left.length - right.length).fill(0), ...right];
    return groups.length === 8 && groups.every((g) => Number.isInteger(g) && g >= 0 && g <= 0xffff) ? groups : null;
}

/** May a request go to this URL? Throws the reason when it may not. */
function checkHost(url: URL, allowed: Set<string> | null, privateNetwork: boolean, redirect: boolean, scopes: Set<string>[] = []): void {
    const what = redirect ? `redirected to ${url.href}, which` : url.origin;
    for (const scope of scopes) {
        if (!hostAllowed(url, scope)) throw new Error(`${what} is not a host this sealed part may reach`);
    }
    if (allowed) {
        if (!hostAllowed(url, allowed)) throw new Error(`${what} is not an allowed host for this document`);
    } else if (!privateNetwork && privateHost(url.hostname)) {
        throw new Error(`${what} is on this machine or a private network, which this document may not reach (the host can allow it with allowPrivateNetwork(), or list it in allowHttp([...]))`);
    }
}

/** A key the host gave for HTTP requests (StofDoc.secret): the key, and the hosts it may go to. */
interface HostKey { key: string; hosts: Set<string>; }

/** The start and end of a key's placeholder (what Http.secret(name) gives document code). */
const SECRET_OPEN = '{{stof.secret:';
const SECRET_CLOSE = '}}';
const KEY_NAME = /^[A-Za-z0-9_.-]{1,128}$/;

/**
 * Put the host's keys in place of their placeholders (Http.secret) in a header value or bearer token, for a request
 * to `url`. Returns the value and whether it carries a key. A key that isn't there, or isn't for this URL's host,
 * is an error (the same as the native runtime).
 */
function fillSecrets(value: string, url: URL, keys: Map<string, HostKey>): [string, boolean] {
    if (!value.includes(SECRET_OPEN)) return [value, false];
    let out = '';
    let rest = value;
    for (;;) {
        const start = rest.indexOf(SECRET_OPEN);
        if (start < 0) break;
        out += rest.slice(0, start);
        const after = rest.slice(start + SECRET_OPEN.length);
        const end = after.indexOf(SECRET_CLOSE);
        if (end < 0) { out += rest.slice(start); rest = ''; break; }
        const name = after.slice(0, end);
        const key = keys.get(name);
        if (!key) throw new Error(`no key named '${name}' for Http::secret (the host gives keys with secret(..))`);
        if (!hostAllowed(url, key.hosts)) throw new Error(`the key '${name}' may not go to ${url.href} (the host gave it for other hosts)`);
        out += key.key;
        rest = after.slice(end + SECRET_CLOSE.length);
    }
    return [out + rest, true];
}

/** A URL's host and port, to tell whether a redirect stays on the same host. */
function hostAndPort(url: URL): string {
    const port = url.port || (url.protocol === 'https:' ? '443' : url.protocol === 'http:' ? '80' : '');
    return `${url.hostname.toLowerCase()}:${port}`;
}

/** What the host gives a document's requests: its allowed hosts, the private network setting, and its keys. */
interface HostNetwork {
    allowed: () => Set<string> | null;
    privateNetwork: () => boolean;
    keys: () => Map<string, HostKey>;
}

/**
 * Send a request for Http.fetch and Http.stream: the host checks (allowed hosts, the private network, a confined
 * part's hosts, on every redirect), the host's keys filled into headers and bearer for their hosts only, and
 * redirects followed on the same host only when a key is carried. Gives the response with its body unread.
 */
async function sendRequest(
    network: HostNetwork,
    url: string,
    method: string,
    body: string | Uint8Array | null,
    headers: StofHeaders,
    timeout: number | null,
    query: StofHeaders,
    bearer: string | null,
    scopes: string[][] | null,
): Promise<Response> {
    const hosts = network.allowed();
    const keys = network.keys();
    const confined = (scopes ?? []).map((list) => new Set(list.map((host) => host.toLowerCase())));
    const entries = (values: StofHeaders): [string, string][] => {
        if (!values) return [];
        const pairs = values instanceof Map ? Array.from(values.entries()) : Object.entries(values);
        return pairs.map(([key, value]) => [String(key), String(value)]);
    };
    // @ts-ignore - location only exists in browsers (resolves relative URLs there)
    const target = new URL(url, typeof location !== 'undefined' ? location.href : undefined);
    for (const [key, value] of entries(query)) target.searchParams.append(key, value);
    const privateOk = network.privateNetwork();
    checkHost(target, hosts, privateOk, false, confined);

    let keyed = false;
    const requestHeaders = new Headers();
    for (const [key, value] of entries(headers)) {
        const [filled, hasKey] = fillSecrets(value, target, keys);
        keyed ||= hasKey;
        requestHeaders.set(key, filled);
    }
    if (bearer) {
        const [filled, hasKey] = fillSecrets(String(bearer), target, keys);
        keyed ||= hasKey;
        requestHeaders.set('Authorization', `Bearer ${filled}`);
    }

    // On servers (no window), follow redirects here so every hop is checked before it's sent. Browsers keep their
    // own redirects (a manual redirect is opaque there) and the final URL is checked; a request carrying a key
    // doesn't follow redirects there at all, since a browser would send its headers to another host.
    // @ts-ignore - window only exists in browsers
    const manual = typeof window === 'undefined';
    let init: RequestInit = {
        method: (method || 'get').toUpperCase(),
        headers: requestHeaders,
        body: (body ?? undefined) as BodyInit | undefined,
        signal: timeout ? AbortSignal.timeout(timeout * 1000) : undefined,
        redirect: manual ? 'manual' : (keyed ? 'error' : 'follow'),
    };
    let current = target;
    let response: Response;
    for (let hops = 0; ; hops++) {
        response = await fetch(current, init);
        const location = response.headers.get('location');
        if (!manual || response.status < 300 || response.status > 399 || !location) break;
        if (hops >= 10) throw new Error('too many redirects');
        const next = new URL(location, current);
        checkHost(next, hosts, privateOk, true, confined);
        await response.body?.cancel();
        if (keyed && hostAndPort(next) !== hostAndPort(target)) {
            throw new Error(`redirected to ${next.href}, another host, with a key from Http::secret (not followed)`);
        }
        const method = init.method ?? 'GET';
        if (response.status === 303 || ((response.status === 301 || response.status === 302) && method === 'POST')) {
            init = { ...init, method: 'GET', body: undefined }; // as fetch does
        }
        if (next.origin !== current.origin) { // as fetch does: credentials don't follow to another origin
            const forwarded = new Headers(init.headers);
            forwarded.delete('authorization');
            forwarded.delete('cookie');
            init = { ...init, headers: forwarded };
        }
        current = next;
    }
    if (!manual && response.url) checkHost(new URL(response.url), hosts, privateOk, true, confined);
    return response;
}

/** A response's status and headers, as a response map (Http.fetch and Http.stream). */
function responseHead(response: Response): Map<string, unknown> {
    const responseHeaders = new Map<string, string>();
    response.headers.forEach((value, key) => responseHeaders.set(key, value));
    const result = new Map<string, unknown>();
    result.set('status', response.status);
    result.set('ok', response.ok);
    result.set('headers', responseHeaders);
    result.set('content_type', response.headers.get('content-type') ?? 'text/plain');
    return result;
}

/**
 * Http.fetch for JavaScript hosts (added by StofDoc.allowHttp()).
 * Same signature and response map as the native runtime's Http.fetch, so documents behave the same everywhere:
 * Http.fetch(url, method = 'get', body = null, headers = null, timeout (seconds) = null, query = null, bearer = null,
 * max (bytes) = null) -> map { status, ok, headers, content_type, bytes }. A response larger than max (by default the
 * call's memory limit) isn't read: the map is { error } instead.
 * From a confined sealed part, Stof adds the host lists it may reach (`scopes`): each must allow every hop.
 */
async function stofFetch(
    network: HostNetwork,
    url: string,
    method: string = 'get',
    body: string | Uint8Array | null = null,
    headers: StofHeaders = null,
    timeout: number | null = null,
    query: StofHeaders = null,
    bearer: string | null = null,
    max: number | null = null,
    scopes: string[][] | null = null,
): Promise<Map<string, unknown>> {
    const response = await sendRequest(network, url, method, body, headers, timeout, query, bearer, scopes);
    const bytes = await readBody(response, max);
    if (typeof bytes === 'string') return new Map<string, unknown>([['error', bytes]]); // too large: not read
    const result = responseHead(response);
    result.set('bytes', bytes);
    return result;
}


/** A streamed response body (Http.stream), read by Http.next. */
interface HostStream {
    reader: ReadableStreamDefaultReader<Uint8Array> | null;
    /** The event parser (the engine's own), made on the first Http.next(resp, 'sse'). */
    sse: StofSse | null;
    /** Bytes read but not given out yet. */
    pending: Uint8Array[];
    read: number;
    max: number | null;
    idle: number | null;
    ended: boolean;
    /** The call that opened it (closed when that call is over). */
    owner: number | null;
}

/** A document's open streams. */
class HostStreams {
    private next = 0;
    private open = new Map<number, HostStream>();

    add(stream: HostStream): number {
        this.next += 1;
        this.open.set(this.next, stream);
        return this.next;
    }

    get(id: number): HostStream | undefined {
        return this.open.get(id);
    }

    /** Close a stream (the download stops). Returns whether it was open. */
    close(id: number): boolean {
        const stream = this.open.get(id);
        if (!stream) return false;
        this.open.delete(id);
        stream.reader?.cancel().catch(() => {});
        try { stream.sse?.free(); } catch { /* engine gone */ }
        return true;
    }

    /** Close the streams a call opened, once it's over. */
    closeOwned(owner: number): void {
        for (const [id, stream] of this.open) {
            if (stream.owner === owner) this.close(id);
        }
    }

    get size(): number {
        return this.open.size;
    }
}

/** The stream id in a response map (Http.stream's), or null. */
function streamId(response: unknown): number | null {
    const id = response instanceof Map ? response.get('stream') : (response as Record<string, unknown> | null)?.['stream'];
    return typeof id === 'number' ? id : null;
}

/**
 * Http.stream for JavaScript hosts: Http.fetch's arguments plus idle (seconds), returning once the status and
 * headers are in, with the body left for Http.next (the map has `stream`, its id, instead of `bytes`).
 */
async function stofStream(
    network: HostNetwork,
    streams: HostStreams,
    owner: number | null,
    url: string,
    method: string = 'get',
    body: string | Uint8Array | null = null,
    headers: StofHeaders = null,
    timeout: number | null = null,
    query: StofHeaders = null,
    bearer: string | null = null,
    max: number | null = null,
    idle: number | null = null,
    scopes: string[][] | null = null,
): Promise<Map<string, unknown>> {
    const response = await sendRequest(network, url, method, body, headers, timeout, query, bearer, scopes);
    const id = streams.add({
        reader: response.body ? response.body.getReader() : null,
        sse: null,
        pending: [],
        read: 0,
        max: max != null && max >= 0 ? max : null,
        idle: idle != null && idle > 0 ? idle : null,
        ended: false,
        owner,
    });
    const result = responseHead(response);
    result.set('stream', id);
    return result;
}

/** Read one more chunk into a stream (or mark it ended); a limit passed is an error. */
async function pullStream(stream: HostStream): Promise<void> {
    if (!stream.reader) { stream.ended = true; return; }
    let result: ReadableStreamReadResult<Uint8Array>;
    if (stream.idle) {
        let timer: ReturnType<typeof setTimeout> | undefined;
        const idle = new Promise<never>((_, reject) => {
            timer = setTimeout(() => reject(new Error(`nothing arrived for ${stream.idle}s (Http.stream's idle)`)), stream.idle! * 1000);
        });
        try { result = await Promise.race([stream.reader.read(), idle]); } finally { clearTimeout(timer); }
    } else {
        result = await stream.reader.read();
    }
    if (result.done) { stream.ended = true; return; }
    stream.read += result.value.length;
    if (stream.max != null && stream.read > stream.max) {
        throw new Error(`the streamed response is larger than ${stream.max} bytes (Http.stream's max, by default the call's memory limit)`);
    }
    stream.pending.push(result.value);
}

/** Join chunks into one. */
function joinChunks(chunks: Uint8Array[]): Uint8Array {
    if (chunks.length === 1) return chunks[0];
    const out = new Uint8Array(chunks.reduce((size, chunk) => size + chunk.length, 0));
    let at = 0;
    for (const chunk of chunks) { out.set(chunk, at); at += chunk.length; }
    return out;
}

/**
 * Http.next for JavaScript hosts: the next chunk of a streamed body (bytes), or with mode 'sse' the next
 * server-sent event (a map: event, data, id), once it arrives. Null once the body has ended (or the stream was
 * closed); an error the download hit is thrown once, and the stream closes.
 */
async function stofNext(streams: HostStreams, response: unknown, mode: string | null = null): Promise<unknown> {
    const id = streamId(response);
    if (id === null) throw new Error('Http::next needs a response from Http::stream');
    if (mode != null && mode !== 'sse' && mode !== 'bytes') throw new Error("Http::next's mode is 'sse', or null for bytes");
    const stream = streams.get(id);
    if (!stream) return null;
    const sse = mode === 'sse';
    try {
        for (;;) {
            if (sse) {
                stream.sse ??= new StofSse();
                for (const chunk of stream.pending.splice(0)) stream.sse.push(chunk);
                const event = stream.sse.next(stream.ended);
                if (event !== null && event !== undefined) return event;
            } else if (stream.pending.length) {
                return joinChunks(stream.pending.splice(0));
            }
            if (stream.ended) { streams.close(id); return null; }
            await pullStream(stream);
        }
    } catch (error) {
        streams.close(id);
        throw error;
    }
}

/** A response's body, up to `max` bytes; a larger one isn't read past the limit (the error, as text). */
async function readBody(response: Response, max: number | null): Promise<Uint8Array | string> {
    if (max == null || !(max >= 0)) return new Uint8Array(await response.arrayBuffer());
    const tooLarge = `the response is larger than ${max} bytes (Http.fetch's max, by default the call's memory limit)`;
    const length = Number(response.headers.get('content-length'));
    if (length > max) {
        await response.body?.cancel();
        return tooLarge;
    }
    if (!response.body) return new Uint8Array(await response.arrayBuffer());
    const reader = response.body.getReader();
    const chunks: Uint8Array[] = [];
    let size = 0;
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        size += value.length;
        if (size > max) {
            await reader.cancel();
            return tooLarge;
        }
        chunks.push(value);
    }
    const out = new Uint8Array(size);
    let at = 0;
    for (const chunk of chunks) {
        out.set(chunk, at);
        at += chunk.length;
    }
    return out;
}


/**
 * A field or function in a Stof text (see `StofDoc.outline`).
 */
export interface StofOutlineDef {
    kind: 'field' | 'fn';
    /** Path from the top level, ending with the name. */
    path: string[];
    name: string;
    /** A field whose value is an object written inline (it can have children). */
    object: boolean;
    /** Where the name is (1-based line, byte column). */
    line: number;
    col: number;
    /** Its source, as if written at column 0: a field's value, or a function from `fn` to the end of its body. */
    value: string;
}

/**
 * An edit to a Stof text (see `StofDoc.edit`). A path is a list of names, or names separated by dots.
 */
export type StofEdit =
    | { set: string | string[]; value: unknown }
    | { set: string | string[]; stof: string }
    | { set_fn: string | string[]; stof: string }
    | { remove: string | string[] }
    | { rename: string | string[]; to: string };


/** How an object is sealed (StofDoc.sealed). */
export interface SealInfo {
    /** Path of the object seal() was called on (this one, or one around it). */
    part: string;
    /** Its fields are frozen. */
    fields: boolean;
    /** It can be removed whole. */
    removable: boolean;
    /** The confinements its code runs under (empty: not confined). */
    confined: { reads: string[] | null, hosts: string[] | null, libs: string[] | null, time: number | null, calls: string[] | null }[];
}


/** A call running as a process you can stop (`doc.procCall`): its id (for `doc.exit(id)`) and its result. */
export interface StofProc {
    readonly id: string;
    readonly result: Promise<unknown>;
}


/** Options for `doc.procCall`. */
export interface StofProcOptions {
    /**
     * The call's own time limit in milliseconds, in place of the document's (setMaxExecutionTime): null for no limit,
     * left out for the document's. Ex. { timeout: 30 * 60_000 } for an agent's loop.
     */
    timeout?: number | null;
}


/**
 * Stof document.
 */
export class StofDoc {
    static readonly VERSION = '0.13.0';
    private static initialized?: Promise<unknown>;
    private static wasmMutex = new WasmMutex();
    stof: Stof;
    /** Why the engine trapped in this document (it can't be used again), or null. */
    crashed: string | null = null;
    private privateNetwork = false;
    /** Hosts Http.fetch may reach (null: any public host). */
    private httpHosts: Set<string> | null = null;
    /** Keys for HTTP requests (secret()), by name: document code only sees their placeholders. */
    private keys = new Map<string, HostKey>();
    /** Streamed bodies open in this document (Http.stream). */
    private streams = new HostStreams();
    /** The call whose step is running (a stream it opens closes when it's over). */
    private activeCall: number | null = null;
    private static callCount = 0;
    /** Calls started with call()/callSource() and not done, by id; true once exit() asked to stop one not started yet. */
    private pendingCalls = new Map<string, boolean>();


    /**
     * Initialize Stof WASM.
     * Use initStof() instead for automatic environment detection.
     */
    static initialize(data?: BufferSource | string): Promise<unknown> {
        if (StofDoc.initialized) {
            return StofDoc.initialized;
        }
        if (data) {
            StofDoc.initialized = init({ module_or_path: data });
        } else {
            StofDoc.initialized = init();
        }
        return StofDoc.initialized;
    }


    /**
     * The fields and functions in a Stof text, with their paths, in the order they're written.
     * Throws if the text doesn't parse. Types the text uses don't need to be defined.
     * Note: make sure initialize has been called on the wasm.
     */
    static outline(text: string): StofOutlineDef[] {
        return JSON.parse(stofOutline(text)) as StofOutlineDef[];
    }


    /**
     * Edit a Stof text in place: set, add, remove, or rename fields and functions by path. Everything else in the
     * text (comments, formatting, other definitions) stays exactly as it was. Throws (changing nothing) if the
     * text or the result doesn't parse, or an edit doesn't make sense.
     * Values are JSON values, or Stof source with `stof` (Ex. `{ set: 'limit.value', stof: '1GB' }`).
     * Note: make sure initialize has been called on the wasm.
     */
    static edit(text: string, edits: StofEdit[]): string {
        return stofEdit(text, JSON.stringify(edits));
    }


    /**
     * Constructor.
     * Make sure to call initalize before using.
     */
    constructor(stof: Stof = new Stof()) {
        this.stof = guardStof(stof, this);
    }


    /**
     * Run a task to the end, one step at a time: each step holds the call gate (one document runs in the engine at
     * a time), and every 20 ms a step yields to the event loop so host promises and timers run. A library function
     * can call back into this document with the async methods (await doc.call(..)): those run between steps.
     * Each step is a synchronous call into the engine, so a trap fails this call (guardStof) instead of escaping.
     */
    private async drive<T>(task: StofTask, finish: (task: StofTask) => T): Promise<T> {
        const owner = ++StofDoc.callCount;
        try {
            for (;;) {
                try {
                    await StofDoc.wasmMutex.acquire();
                } catch (error) {
                    this.stof.fail(task, `the host's call gate failed to acquire: ${error instanceof Error ? error.message : String(error)}`);
                    break;
                }
                let status: number;
                try {
                    this.activeCall = owner;
                    status = this.stof.step(task);
                } finally {
                    this.activeCall = null;
                    StofDoc.wasmMutex.release();
                }
                if (status === 0) break;
                if (status === 2) await yieldToEventLoop();
            }
            return finish(task);
        } finally {
            this.streams.closeOwned(owner); // a call's streams close when it's over
            try { task.free(); } catch { /* already gone with a crashed engine */ }
        }
    }


    /**
     * Ensure stof is initialized before creating a new instance.
     */
    static async new(src?: string | Record<string, unknown> | Uint8Array, format: string = "stof", profile: 'prod' | 'test' = 'prod'): Promise<StofDoc> {
        await initStof();
        const doc = new StofDoc();
        if (src) doc.parse(src, format, undefined, profile);
        return doc;
    }


    /**
     * Parse a JS object into a StofDoc.
     */
    static async parse(obj: Record<string, unknown>): Promise<StofDoc> {
        const doc = await StofDoc.new();
        doc.stof.objImport(obj, null);
        return doc;
    }


    /**
     * Sync parse a JS object into a StofDoc.
     * Note: make sure initialize has been called on the wasm.
     */
    static sync_parse(obj: Record<string, unknown>): StofDoc {
        const doc = new StofDoc();
        doc.stof.objImport(obj, null);
        return doc;
    }


    /**
     * Parse string source, array, or a JS record, into the main root or the object at `node` (a path, Ex.
     * 'plugins.weather', or an object ID); a path with no object there is an error.
     *
     * Profile 'untrusted' is for Stof source from somewhere else: declarations only. Nothing runs while it's parsed
     * (field and attribute values must be literals; no #[init]), it imports nothing, and it declares no #[type]s.
     * Parse it into a fresh object (remove it if the parse fails), then seal that object confined before calling
     * anything in it: doc.seal(node, { reads: [], hosts: [...], libs: [...], time: 2000 }).
     */
    parse(src: string | Record<string, unknown> | Uint8Array, format: string = "stof", node: string | null = null, profile: 'prod' | 'test' | 'untrusted' = 'prod'): boolean {
        if (typeof src === 'string') {
            return this.stof.stringImport(src, format, node, profile);
        } else if (src instanceof Uint8Array) {
            return this.stof.binaryImport(src, format, node, profile);
        }
        return this.stof.objImport(src, node);
    }


    /**
     * Add JS library function.
     * The function can call back into this document with the async methods (await doc.call(..), doc.callSource(..)),
     * which run once Stof's current step is done. Synchronous methods (get, set, sync_call, stringify, ..) called
     * before the function's first await find the document busy and throw; call them after an await instead.
     */
    // deno-lint-ignore ban-types
    lib(library: string, name: string, func: Function, is_async?: boolean, params?: string[]) {
        const docid = this.stof.docid();
        const async_fn = is_async ?? func.constructor.name === "AsyncFunction";
        const stofFunc = new StofFunc(docid, library, name, func, async_fn);
        if (params) stofFunc.setParams(params); // lets Stof call it with named arguments
        this.stof.js_library_function(stofFunc);
    }


    /**
     * Give this document network access: the Http library, with Http.fetch backed by the JavaScript fetch API.
     * Off by default: a document can only read and change itself and call the functions you add with lib().
     * With hosts, requests (and redirects) to any other host fail. An entry is a host name (any port,
     * Ex. "api.example.com") or a host and port ("localhost:8080").
     * Without hosts, any public host: this machine and private networks (localhost, 10.x, 192.168.x, 169.254.x where
     * cloud metadata services live, `*.internal`, ...) stay off limits unless you call allowPrivateNetwork().
     * Addresses and names are checked as written (and on every redirect, on servers); JavaScript can't see what a
     * name resolves to, so list the hosts when that matters.
     * Calling it again with hosts adds them (without, it allows any public host).
     */
    allowHttp(hosts?: string[]): void {
        this.stof.allowHttp(); // Http helpers (Http.text, Http.parse, Http.success, ...)
        if (hosts) {
            const listed = this.httpHosts ?? new Set<string>();
            for (const host of hosts) listed.add(host.trim().toLowerCase());
            this.httpHosts = listed;
        } else {
            this.httpHosts = null;
        }
        const network: HostNetwork = {
            allowed: () => this.httpHosts,
            privateNetwork: () => this.privateNetwork,
            keys: () => this.keys,
        };
        const hostFetch = (...args: unknown[]) => (stofFetch as Function)(network, ...args);
        this.lib('Http', 'fetch', hostFetch, true, ['url', 'method', 'body', 'headers', 'timeout', 'query', 'bearer', 'max']);
        // the call opening a stream is the one whose step is running now (this runs before any await)
        const hostStream = (...args: unknown[]) => (stofStream as Function)(network, this.streams, this.activeCall, ...args);
        this.lib('Http', 'stream', hostStream, true, ['url', 'method', 'body', 'headers', 'timeout', 'query', 'bearer', 'max', 'idle']);
        this.lib('Http', 'next', (response: unknown, mode: string | null = null) => stofNext(this.streams, response, mode), true, ['response', 'mode']);
        this.lib('Http', 'close', (response: unknown) => { const id = streamId(response); return id !== null && this.streams.close(id); }, false, ['response']);
    }


    /**
     * Give this document a key for HTTP requests (Ex. an API key) that its code can use but not read:
     * Http.secret(name) in Stof gives a placeholder, and the key goes in its place in a request's headers (or bearer),
     * only for these hosts. A request carrying it to any other host fails, and on servers it follows redirects only on
     * the same host (in browsers, not at all). Calling it again with the same name replaces it.
     * Ex. doc.secret('anthropic', process.env.ANTHROPIC_API_KEY, ['api.anthropic.com'])
     */
    secret(name: string, key: string, hosts: string[]): void {
        if (!KEY_NAME.test(name)) throw new Error(`'${name}' isn't a key name (letters, digits, '_', '-', and '.')`);
        this.keys.set(name, { key, hosts: new Set(hosts.map((host) => host.trim().toLowerCase())) });
    }


    /** Remove a key given with secret(): requests that use it fail from now on. Returns whether there was one. */
    removeSecret(name: string): boolean {
        return this.keys.delete(name);
    }


    /**
     * Stop allowing these hosts (listed with allowHttp([...])): requests to them fail from now on. Removing every
     * listed host leaves none allowed (not any host). Returns false when any host is allowed (allowHttp() without a
     * list), which has no list to remove from.
     */
    disallowHttp(hosts: string[]): boolean {
        if (!this.httpHosts) return false;
        for (const host of hosts) this.httpHosts.delete(host.trim().toLowerCase());
        return true;
    }


    /**
     * Let a document allowed any host (allowHttp() without a list) reach this machine and private networks too.
     * Off by default. Prefer listing the hosts it needs (allowHttp(['localhost:8080'])).
     */
    allowPrivateNetwork(): void {
        this.privateNetwork = true;
    }


    /**
     * How long a call can run, in milliseconds, before it fails with an execution timeout (null for no limit).
     * Defaults to 120,000 (2 minutes).
     */
    setMaxExecutionTime(ms: number | null): void {
        this.stof.setMaxExecutionTime(ms ?? undefined);
    }


    /**
     * How much memory a call can use, in bytes, before it fails with a memory limit error (null for no limit).
     * Defaults to 268,435,456 (256 MB). A document that runs away (Ex. a string doubled in a loop) fails with an
     * error instead of running the engine out of memory, which can't be recovered from.
     */
    setMaxMemory(bytes: number | null): void {
        this.stof.setMaxMemory(bytes ?? undefined);
    }


    /**
     * Elements the html format may write (Ex. the components your page renders): only these, instead of the
     * standard HTML elements and custom elements. Documents can't change it. Calling it again adds elements.
     */
    allowHtmlTags(tags: string[]): void {
        this.stof.allowHtmlTags(tags);
    }


    /**
     * Seal an object (a path, or a type as "<Name>") and everything under it: its functions can be called but not
     * changed, by this document's code or by you (until unseal). Fields still change unless `fields` is true.
     * Returns the digest. Throws (sealing nothing) when a check fails:
     * - `digest`: only if the object's digest is this one.
     * - `publicKey` and `signature`: only if the digest is signed by that key, under the context 'stof/seal'
     *   (made with StofDoc.sign(secretKey, 'stof/seal', digest), or Key::sign in Stof).
     *
     * And how it's sealed:
     * - `removable`: it can still be removed whole (nothing in it can change; it can't be moved or renamed).
     * - `reads` (paths, or types as "<Name>"): confine its code. While it runs, it finds only itself and the objects
     *   at these paths (looked up each time it's entered), changes only itself, and can't hand anything else to a
     *   library function. `[]`: only itself.
     * - `hosts`: its Http.fetch reaches only these hosts (your allowHttp list still applies). `[]`: no network.
     * - `libs`: its code calls only these libraries (Ex. ['Std', 'Str', 'Http']), your own (doc.lib(...)) included,
     *   so code from somewhere else can't use a function you gave the document. `[]`: no library calls.
     * - `time` (ms): its code runs for at most this long each time it's entered, on top of the call's own limit.
     * - `calls` (function paths, Ex. ['link.request']): gates, its only way to anything else. Its code may call these
     *   functions, which run unconfined, as themselves. Hand them in as values first (a field made in the part:
     *   doc.parse('api: { request: root.link.request }', 'stof', path)), then seal once with everything.
     *
     * Ex. doc.seal('<Engine>', { publicKey: ENGINE_KEY, signature: ENGINE_SIGNATURE })
     * Ex. doc.seal('plugins.weather', { removable: true, reads: ['inputs'], hosts: ['api.weather.example'], libs: ['Std', 'Str', 'Http'], time: 2000 })
     */
    seal(path: string, options: { fields?: boolean, digest?: string, publicKey?: string, signature?: string, removable?: boolean, reads?: string[], hosts?: string[], libs?: string[], time?: number, calls?: string[] } = {}): string {
        return this.stof.seal(path, options.fields ?? false, options.digest, options.publicKey, options.signature, options.removable ?? false, options.reads, options.hosts, options.libs, options.time, options.calls);
    }


    /**
     * How an object (a path, or a type as "<Name>") is sealed, or null when it isn't: the `part` that was sealed
     * (its path: this object, or one around it), `fields` (frozen), `removable`, and `confined` (one { reads, hosts,
     * libs, time } per confinement its code runs under; empty when it isn't confined).
     */
    sealed(path: string): SealInfo | null {
        const info = this.stof.sealed(path);
        return info ? JSON.parse(info) as SealInfo : null;
    }


    /**
     * Unseal an object that seal() sealed.
     */
    unseal(path: string): void {
        this.stof.unseal(path);
    }


    /**
     * The seal digest of an object (a path, or a type as "<Name>"): a SHA-256 (hex) over its functions and
     * structure, and its fields' values when `fields` is true. The same for the same part in any document, parsed
     * or loaded, wherever it sits.
     */
    digest(path: string, fields: boolean = false): string {
        return this.stof.digest(path, fields);
    }


    /**
     * A new secret key (base64, 32 bytes from the system's secure random source). Keep it secret; share
     * StofDoc.publicKey(secretKey). The same as Key::generate() in Stof.
     */
    static generateKey(): string {
        return stofGenerateKey();
    }


    /**
     * The public key (base64) for a secret key. Anyone with it can check your signatures, but can't make them.
     */
    static publicKey(secretKey: string): string {
        return stofPublicKey(secretKey);
    }


    /**
     * Sign a message (a string's UTF-8 bytes, or bytes) under a context (Ex. 'orders/v1') with a secret key.
     * Returns the signature (base64). It verifies only under the same context: StofDoc.verify here, or
     * Key::verify in a document. To sign a part for seal(): StofDoc.sign(secretKey, 'stof/seal', doc.digest(path)).
     */
    static sign(secretKey: string, context: string, message: string | Uint8Array): string {
        return stofSign(secretKey, context, message);
    }


    /**
     * Is this a signature over exactly this message (string or bytes), under this context, by this public key?
     */
    static verify(publicKey: string, context: string, message: string | Uint8Array, signature: string): boolean {
        return stofVerify(publicKey, context, message, signature);
    }


    /**
     * Attributes the html format writes only when you allow them: `style`, `action`, and `formaction` (off by
     * default, since CSS can restyle or cover your page and forms can post elsewhere). Documents can't change it.
     * Calling it again adds attributes.
     */
    allowHtmlAttributes(attributes: string[]): void {
        this.stof.allowHtmlAttributes(attributes);
    }


    /**
     * Keep each function's source text when parsing from now on (off by default), so `stringify('stof')` writes
     * functions as Stof instead of data blocks. It costs the memory of the text. Call it before parsing.
     */
    keepSource(keep: boolean = true): void {
        this.stof.keepSource(keep);
    }


    /**
     * Print nothing to the console (off by default): no parse warnings, test progress, or pln/err/dbg output.
     * Results and errors still come back (Ex. `test` still returns its report).
     */
    quiet(quiet: boolean = true): void {
        this.stof.quiet(quiet);
    }


    /**
     * Run this document with a given set of Stof attributes.
     * Will run all #[main] functions by default.
     */
    async run(attr: string | string[] = 'main'): Promise<string> {
        await Promise.resolve(); // start after the current step, like before (a library function can call back)
        const task = this.stof.start_run(attr);
        return await this.drive(task, (task) => this.stof.report(task));
    }


    /**
     * Run this document with a given set of Stof attributes (synchronously).
     * Will run all #[main] functions by default.
     * Note: any async TS library functions called will not work with synchronous exec (ex. fetch).
     */
    sync_run(attr: string | string[] = 'main'): string {
        return this.stof.sync_run(attr);
    }


    /**
     * Call a specific Stof function by path/name.
     */
    async call(path: string, ...args: unknown[]): Promise<unknown> {
        if (!path.includes('.')) path = 'root.' + path; // assume root node if not specified
        await Promise.resolve(); // start after the current step, like before (a library function can call back)
        const task = this.stof.start_call(path, args, null, undefined);
        return await this.drive(task, (task) => this.stof.result(task));
    }


    /**
     * Call a Stof function by path/name as a process you can stop: gives its `id` right away and its `result` (a
     * promise). `doc.exit(id)` stops it; its result is then undefined. For long-running calls (Ex. an agent's loop),
     * so it takes its own time limit (`options.timeout`) in place of the document's max execution time.
     * Ex. const proc = doc.procCall('agent.run', [request], { timeout: null }); stop.onclick = () => doc.exit(proc.id);
     */
    procCall(path: string, args: unknown[] = [], options: StofProcOptions = {}): StofProc {
        if (!path.includes('.')) path = 'root.' + path; // assume root node if not specified
        const timeout = 'timeout' in options ? options.timeout : undefined;
        return this.startCall((id) => this.stof.start_call(path, args, id, timeout));
    }


    /**
     * Stop a running process by its id (`doc.procCall(..).id`): its processes end at their next step, the streams it
     * opened close, and its result is undefined. Returns whether it was running.
     */
    exit(id: string): boolean {
        if (!this.pendingCalls.has(id)) return false;
        if (!this.stof.exit(id)) this.pendingCalls.set(id, true); // not started yet: stopped as it starts
        return true;
    }


    /** Start a call with a new id (exit(id) stops it), after the current step (a library function can call back). */
    private startCall(start: (id: string) => StofTask): StofProc {
        const id = `call-${++StofDoc.callCount}`;
        this.pendingCalls.set(id, false);
        const run = async () => {
            try {
                await Promise.resolve();
                const task = start(id);
                if (this.pendingCalls.get(id)) this.stof.exit(id);
                return await this.drive(task, (task) => this.stof.result(task));
            } finally {
                this.pendingCalls.delete(id);
            }
        };
        return { id, result: run() };
    }


    /**
     * Call a specific Stof function by path/name.
     * Note: any async TS library functions called will not work with synchronous exec (ex. fetch).
     */
    sync_call(path: string, ...args: unknown[]): unknown {
        if (!path.includes('.')) path = 'root.' + path; // assume root node if not specified
        return this.stof.sync_call(path, args);
    }


    /**
     * Call a function from Stof source without adding it to this document (Ex. a one-off script or check).
     * The source's first function runs as if it were defined on node (an object's path or ID, the root by default),
     * and everything the source declares is removed after the call.
     * Ex. await doc.callSource('fn total(qty: int) -> float { self.price * qty }', [3]);
     */
    async callSource(src: string, args: unknown[] = [], node: string | null = null): Promise<unknown> {
        await Promise.resolve(); // start after the current step, like before (a library function can call back)
        const task = this.stof.start_call_source(src, args, node);
        return await this.drive(task, (task) => this.stof.result(task));
    }


    /**
     * Run this document's #[load] functions (in node and the objects in it, an object path or ID, or the whole
     * document), which bring in its dependencies (Ex. with import), and wait for them. Returns how many ran.
     * Call it after parsing; it's safe to call again (imports already there aren't fetched). Imports use this
     * document's Http.fetch, so allow the hosts they need first (allowHttp).
     * Ex. const doc = await StofDoc.new(src); doc.allowHttp(['example.com']); await doc.load();
     */
    async load(node: string | null = null): Promise<number> {
        const src = node === null ? 'fn load_all() -> int await load()' : 'fn load_here() -> int await load(self)';
        return await this.callSource(src, [], node) as number;
    }


    /**
     * Call a function from Stof source without adding it to this document (synchronously).
     * Note: any async TS library functions called will not work with synchronous exec (ex. fetch).
     */
    sync_callSource(src: string, args: unknown[] = [], node: string | null = null): unknown {
        return this.stof.sync_call_source(src, args, node);
    }


    /**
     * Remove a field, function, or object by path (Ex. "config.staging"), like drop() in Stof.
     * A field that holds an object drops the object too, unless shallow (then only the field is removed).
     * Returns true if something was removed.
     */
    remove(path: string, shallow: boolean = false): boolean {
        return this.stof.remove(path, shallow);
    }


    /**
     * Get a value from this graph by path and an optional starting object ID.
     */
    get(path: string, start_obj_id: string | null = null): unknown {
        if (!path.includes('.')) path = 'self.' + path;
        return this.stof.get(path, start_obj_id);
    }


    /**
     * Set a value on this graph by path.
     * Returns true if successfully set.
     */
    set(path: string, value: unknown, start_obj_id: string | null = null): boolean {
        if (!path.includes('.')) path = 'self.' + path;
        return this.stof.set(path, value, start_obj_id);
    }


    /**
     * Stringify this doc into a format (JSON by default).
     * Node is an object's path (Ex. "config.production") or ID; the whole document by default.
     * Computed values (Ex. #[attr] functions in html) are called first; for one that calls an async host function,
     * stringify from Stof instead (Ex. callSource('fn f() -> str { stringify("html", self) }', [], node)).
     */
    stringify(format: string = "json", node: string | null = null): string {
        return this.stof.stringExport(format, node);
    }


    /**
     * Blobify this doc (or a specific node) into a format (JSON by default).
     * Node is an object's path (Ex. "config.production") or ID; the whole document by default.
     */
    blobify(format: string = "json", node: string | null = null): Uint8Array {
        return this.stof.binaryExport(format, node);
    }


    /**
     * To JS record.
     * Node is an object's path (Ex. "config.production") or ID; the whole document by default.
     */
    record(node: string | null = null): Record<string, unknown> {
        return JSON.parse(this.stringify('json', node));
    }


    /**
     * Free WASM resources.
     * Call this when you're done with the document to prevent memory leaks.
     */
    dispose(): void {
        if (this.stof && typeof this.stof.free === 'function') {
            this.stof.free();
        }
    }


    /**
     * Create a deep copy of this document.
     */
    async clone(): Promise<StofDoc> {
        const serialized = this.stof.binaryExport('bstf', null);
        const doc = await StofDoc.new();
        doc.stof.binaryImport(serialized, 'bstf', null, 'prod');
        return doc;
    }
}
