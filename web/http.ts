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

// The Http library for JavaScript hosts (StofDoc.allowHttp): Http.fetch, Http.stream, Http.next, and Http.close over
// the fetch API, with the same checks as the native runtime: allowed hosts, the private network, confined parts'
// host lists, and keys (Http.secret) put in headers only for their hosts.

import { StofAws, StofSse, awsSign } from './pkg/stof.js';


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
export interface HostKey { key: string; hosts: Set<string>; }

/** Keys the document gave itself (Http::secret(name, key, hosts)), by name: Stof adds them to its requests. */
export type DocumentKeys = Record<string, { key: string; hosts: string[] }>;

/** The start and end of a key's placeholder (what Http.secret(name) gives document code). */
const SECRET_OPEN = '{{stof.secret:';
const SECRET_CLOSE = '}}';
export const KEY_NAME = /^[A-Za-z0-9_.-]{1,128}$/;

/**
 * Put the host's keys in place of their placeholders (Http.secret) in a header value or bearer token, for a request
 * to `url`. Returns the value and whether it carries a key. A key that isn't there, or isn't for this URL's host,
 * is an error (the same as the native runtime).
 */
function fillSecrets(value: string, url: URL, keys: (name: string) => HostKey | undefined): [string, boolean] {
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
        const key = keys(name);
        if (!key) throw new Error(`no key named '${name}' for Http::secret (the host gives keys with secret(..), or the document with Http::secret(name, key, hosts))`);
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
export interface HostNetwork {
    allowed: () => Set<string> | null;
    privateNetwork: () => boolean;
    /** The key the host gave with this name (StofDoc.secret). */
    keys: (name: string) => HostKey | undefined;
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
    sign: StofHeaders,
    scopes: string[][] | null,
    documentKeys: DocumentKeys | null,
): Promise<Response> {
    const hosts = network.allowed();
    // the host's key wins over the document's own with the same name
    const keys = (name: string): HostKey | undefined => {
        const own = documentKeys?.[name];
        return network.keys(name) ?? (own ? { key: own.key, hosts: new Set(own.hosts) } : undefined);
    };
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
    if (sign) {
        // signed as sent (the query is in the URL), with the host's key in place of its placeholder
        const fields = new Map(entries(sign));
        const key = fields.get('aws');
        if (key == null) throw new Error("sign names how to sign: {'aws': Http::secret(name), 'region': .., 'service': ..}");
        const region = fields.get('region');
        const service = fields.get('service');
        if (region == null || service == null) throw new Error("signing for AWS needs a 'region' and a 'service' (Ex. 'bedrock')");
        const [filled, hasKey] = fillSecrets(key, target, keys);
        keyed ||= hasKey;
        const bytes = body == null ? new Uint8Array() : typeof body === 'string' ? new TextEncoder().encode(body) : body;
        const now = new Date().toISOString().replace(/[-:]/g, '').replace(/\.\d{3}/, ''); // 20150830T123600Z
        const signed = awsSign((method || 'get').toUpperCase(), target.href, bytes, filled, region, service, now) as Map<string, string>;
        for (const [name, value] of signed) requestHeaders.set(name, value);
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
 * max (bytes) = null, sign = null) -> map { status, ok, headers, content_type, bytes }. A response larger than max (by
 * default the call's memory limit) isn't read: the map is { error } instead. `sign` signs the request (AWS Signature
 * Version 4, with the engine's own signer).
 * From a confined sealed part, Stof adds the host lists it may reach (`scopes`): each must allow every hop.
 * When the document gave itself keys (Http::secret(name, key, hosts)), Stof adds them too (`documentKeys`).
 */
export async function stofFetch(
    network: HostNetwork,
    url: string,
    method: string = 'get',
    body: string | Uint8Array | null = null,
    headers: StofHeaders = null,
    timeout: number | null = null,
    query: StofHeaders = null,
    bearer: string | null = null,
    max: number | null = null,
    sign: StofHeaders = null,
    scopes: string[][] | null = null,
    documentKeys: DocumentKeys | null = null,
): Promise<Map<string, unknown>> {
    const response = await sendRequest(network, url, method, body, headers, timeout, query, bearer, sign, scopes, documentKeys);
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
    /** The AWS event stream reader (the engine's own), made on the first Http.next(resp, 'aws'). */
    aws?: StofAws | null;
    /** Bytes read but not given out yet. */
    pending: Uint8Array[];
    read: number;
    max: number | null;
    idle: number | null;
    ended: boolean;
    /** The call that opened it (closed if that call fails or is stopped), or null once it's the document's. */
    owner: number | null;
}

/** A document's open streams. */
export class HostStreams {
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
    /** Close everything open (the document was disposed). */
    closeAll(): void {
        for (const id of [...(this.open.keys())]) this.close(id);
    }

    closeOwned(owner: number): void {
        for (const [id, stream] of this.open) {
            if (stream.owner === owner) this.close(id);
        }
    }

    /** A call returned: the streams it opened are the document's now (open until read to the end or closed). */
    release(owner: number): void {
        for (const stream of this.open.values()) {
            if (stream.owner === owner) stream.owner = null;
        }
    }

    get size(): number {
        return this.open.size;
    }
}

/** The stream id in a response map (Http.stream's), or null. */
export function streamId(response: unknown): number | null {
    const id = response instanceof Map ? response.get('stream') : (response as Record<string, unknown> | null)?.['stream'];
    return typeof id === 'number' ? id : null;
}

/**
 * Http.stream for JavaScript hosts: Http.fetch's arguments plus idle (seconds), returning once the status and
 * headers are in, with the body left for Http.next (the map has `stream`, its id, instead of `bytes`).
 */
export async function stofStream(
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
    sign: StofHeaders = null,
    scopes: string[][] | null = null,
    documentKeys: DocumentKeys | null = null,
): Promise<Map<string, unknown>> {
    const response = await sendRequest(network, url, method, body, headers, timeout, query, bearer, sign, scopes, documentKeys);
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
 * server-sent event (a map: event, data, id), or with mode 'aws' the next AWS event stream message (a map: event,
 * type, data), once it arrives. Null once the body has ended (or the stream was
 * closed); an error the download hit is thrown once, and the stream closes.
 */
export async function stofNext(streams: HostStreams, response: unknown, mode: string | null = null): Promise<unknown> {
    const id = streamId(response);
    if (id === null) throw new Error('Http::next needs a response from Http::stream');
    if (mode != null && mode !== 'sse' && mode !== 'aws' && mode !== 'bytes') throw new Error("Http::next's mode is 'sse', 'aws', or null for bytes");
    const stream = streams.get(id);
    if (!stream) return null;
    const sse = mode === 'sse';
    try {
        for (;;) {
            if (mode === 'aws') {
                stream.aws ??= new StofAws();
                for (const chunk of stream.pending.splice(0)) stream.aws.push(chunk);
                const message = stream.aws.next();
                if (message !== null && message !== undefined) return message;
            } else if (sse) {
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
