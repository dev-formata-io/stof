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

// The Stof document for JavaScript hosts (StofDoc). The Http library it gives documents is in http.ts, the AI host
// providers (aiProvider) in ai.ts, and logging in to MCP servers (mcpLogin) in mcp.ts.

// @deno-types="./pkg/stof.d.ts"
import init, { Stof, StofFunc, StofTask, stofOutline, stofEdit, stofSign, stofVerify, stofPublicKey, stofGenerateKey, stofWakeListener, stofUnlockKey, stofUnlockPublic, stofSealKeyring, stofOpenKeyring } from './pkg/stof.js';
import { type HostKey, type HostNetwork, HostStreams, KEY_NAME, stofFetch, stofNext, stofStream, streamId } from './http.js';
import { AiHost, type AiProvider } from './ai.js';
import { mcpLogin, mcpRefresh, type McpLoginOptions, type McpTokens } from './mcp.js';
// @deno-types="./pkg/stof.d.ts"
export * from './pkg/stof.js';
export { toPlain } from './ai.js';
export type { AiCall, AiEvent, AiProvider } from './ai.js';
export type { McpLoginOptions, McpTokens } from './mcp.js';


// `using doc = await StofDoc.new()` disposes the document at the end of its scope. Runtimes without Symbol.dispose
// get the same symbol TypeScript's own `using` helpers fall back to, so it works there too.
(Symbol as { dispose?: symbol }).dispose ??= Symbol.for('Symbol.dispose');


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
            // straight to the next call (its promise continues once this frame completes), unless the event loop
            // hasn't had a turn for EVENT_LOOP_TURN ms: then after one, so I/O and timers aren't held off
            watchTurns();
            if (now() - turnStarted < EVENT_LOOP_TURN) next();
            else yieldToEventLoop().then(next);
        } else {
            this.locked = false;
        }
    }
}


/**
 * The engine trapped (Ex. ran out of memory, or an internal error): WebAssembly stopped in the middle of a call,
 * so that document's state can't be trusted. Other documents keep working; this one only throws this error.
 * When WebAssembly's memory is nearly full (it can't grow past 4 GB), the likely reason is documents that were
 * never disposed, so the error says so.
 */
function crashedError(reason: string): Error {
    return new Error(`the Stof document crashed (${reason}) and can't be used again: create a new document${memoryFull()}`);
}

/** Why a trap probably happened, when WebAssembly's memory is nearly full (it can't grow past 4 GB), or ''. */
function memoryFull(): string {
    const memory = StofDoc['memory']?.buffer.byteLength ?? 0;
    if (memory < 3.5 * 1024 ** 3) return '';
    return `. WebAssembly's memory is nearly full (${(memory / 1024 ** 3).toFixed(1)} GB of 4): dispose of documents you're done with (doc.dispose(), or \`using doc = ..\`)`;
}

/** A new engine for a document. A trap here is reported like one in a call (Ex. memory full of undisposed documents). */
function newEngine(): Stof {
    try {
        return new Stof();
    } catch (error) {
        if (error instanceof WebAssembly.RuntimeError) throw new Error(`couldn't create a Stof document (${error.message})${memoryFull()}`);
        throw error;
    }
}

/**
 * A Stof call that failed (`call`, `procCall`, `sync_call`, `callSource`, ...). `message` says why, the same text a
 * failed call threw before 0.15 (and `String(error)` gives it alone, as it did). `value` is what the document threw
 * when the call failed because something threw (Ex. `throw({ kind: 'denied', message: 'out of budget' })`), as call
 * results come (maps are Maps: `toPlain(error.value)`); undefined when it failed some other way.
 */
export class StofError extends Error {
    /** What the document threw, or undefined when the call failed some other way. */
    declare readonly value: unknown;

    constructor(message: string, value?: unknown) {
        super(message);
        this.name = 'StofError';
        Object.defineProperty(this, 'value', { value, enumerable: true });
    }

    /** The message alone, as a failed call's text was. */
    override toString(): string {
        return this.message;
    }
}

/** A failed call's error from the engine (an Error named 'StofError', with its `value`), as a StofError. */
function asStofError(error: unknown): unknown {
    if (error instanceof Error && error.name === 'StofError' && !(error instanceof StofError)) Object.setPrototypeOf(error, StofError.prototype);
    return error;
}

/** The error for using a document after dispose(). */
function disposedError(): Error {
    return new Error('this Stof document was disposed: create a new document');
}

/**
 * The document's engine, with every call into WebAssembly checked: a trap marks the document crashed and throws
 * an error saying so (instead of "busy" forever, since the trap left it mid-call), and so does every later call.
 * After dispose(), every call throws an error saying the document was disposed.
 */
function guardStof(stof: Stof, doc: { crashed: string | null, disposed: boolean }): Stof {
    const guarded = new Map<PropertyKey, unknown>();
    return new Proxy(stof, {
        get(target, prop, receiver) {
            const value = Reflect.get(target, prop, receiver);
            if (typeof value !== 'function') return value;
            let fn = guarded.get(prop) as Function | undefined;
            if (!fn) {
                fn = function (...args: unknown[]) {
                    if (doc.disposed) {
                        if (prop === 'free') return; // disposing twice is fine
                        throw disposedError();
                    }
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
                        throw asStofError(error);
                    }
                };
                guarded.set(prop, fn);
            }
            return fn;
        },
    });
}

/** What an idle task waits on (Stof.waits): its wake references' IDs, ms until its wake time (or null), and ready. */
interface TaskWaits { ids: number[]; wakeIn: number | null; ready: boolean }

/** Calls asleep on each wake reference (by its ID), and every asleep call (a stop wakes them all). */
const sleepers = new Map<number, Set<() => void>>();
const allSleepers = new Set<() => void>();

/** The engine's wake listener (stofWakeListener): a wake reference was set, so the calls asleep on it go on. */
function wakeSleepers(id: number): void {
    const asleep = sleepers.get(id);
    if (!asleep) return;
    sleepers.delete(id);
    for (const wake of asleep) wake();
}

/** Wake every asleep call (Ex. one was stopped: it ends at its next step). */
function wakeAllSleepers(): void {
    for (const wake of [...allSleepers]) wake();
}

/** The longest an idle call sleeps before it checks again: a safety net, never how it usually wakes. */
const WAIT_BACKSTOP_MS = 250;

/**
 * Sleep until something an idle task waits on happens: one of its wake references is set (the engine's wake
 * listener), its wake time comes (Ex. a sleep, or its time limit), or a stop wakes every call. Nothing polls in the
 * meantime: the event loop is the host's to run (fetches, timers, other calls). One already set yields and goes on.
 */
function sleepUntilWoken(waits: TaskWaits): Promise<void> {
    if (waits.ready) return yieldToEventLoop();
    return new Promise<void>((resolve) => {
        let timer: ReturnType<typeof setTimeout> | undefined;
        const wake = () => {
            if (!allSleepers.delete(wake)) return; // woken already
            clearTimeout(timer);
            for (const id of waits.ids) {
                const asleep = sleepers.get(id);
                if (asleep?.delete(wake) && asleep.size === 0) sleepers.delete(id);
            }
            resolve();
        };
        allSleepers.add(wake);
        for (const id of waits.ids) {
            let asleep = sleepers.get(id);
            if (!asleep) sleepers.set(id, asleep = new Set());
            asleep.add(wake);
        }
        const limit = waits.wakeIn == null ? WAIT_BACKSTOP_MS : Math.min(waits.wakeIn, WAIT_BACKSTOP_MS);
        timer = setTimeout(wake, Math.max(0, Math.ceil(limit)));
    });
}

/** The most the engine runs (across calls and documents) before the event loop gets a turn, in ms. */
const EVENT_LOOP_TURN = 10;

/** When the event loop last had a turn, as far as the engine knows (see watchTurns). */
let turnStarted = 0;
/** Whether a macrotask is waiting to tell the engine the event loop had a turn. */
let turnWatched = false;
const now = (): number => (typeof performance !== 'undefined' ? performance.now() : Date.now());

/**
 * Count from now until the event loop's next turn, if nothing is counting yet: a macrotask that runs on its next turn
 * says it had one. Handoffs between calls are promises, which run before it: while it hasn't run, the loop is held.
 */
function watchTurns(): void {
    if (turnWatched) return;
    turnWatched = true;
    turnStarted = now();
    const turned = () => { turnWatched = false; turnStarted = now(); };
    // @ts-ignore - setImmediate is Node's (and Bun's), not every host's
    if (typeof setImmediate === 'function') setImmediate(turned);
    else if (typeof setTimeout === 'function') setTimeout(turned, 0);
}

/**
 * Yield to the event loop's macrotask queue, so host promises, I/O, and timers run. With setImmediate (Node, Bun), a
 * macrotask after the loop's I/O and due timers, without a timer's wait (on Windows a timer waits for the system's
 * ~15.6 ms tick); otherwise a timer.
 */
function yieldToEventLoop(): Promise<void> {
    // @ts-ignore - setImmediate is Node's (and Bun's), not every host's
    const resume = (resolve: () => void) => () => { turnStarted = now(); resolve(); };
    // @ts-ignore - setImmediate is Node's (and Bun's), not every host's
    if (typeof setImmediate === 'function') return new Promise((resolve) => setImmediate(resume(resolve)));
    if (typeof setTimeout !== 'function') return Promise.resolve();
    return new Promise((resolve) => setTimeout(resume(resolve), 0));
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
    confined: { reads: string[] | null, writes: string[], hosts: string[] | null, libs: string[] | null, time: number | null, memory: number | null, calls: string[] | null }[];
}


/** A library function added with lib(), and what clone() needs to add it to a copy. */
interface LibEntry {
    library: string;
    name: string;
    func: Function;
    isAsync: boolean;
    params?: string[];
    /** Added by this SDK for the document (allowHttp, aiProvider): a copy gets its own instead of sharing it. */
    host: boolean;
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
    static readonly VERSION = '0.14.10';
    private static initialized?: Promise<unknown>;
    /** The engine's WebAssembly memory, once initialized (crashedError looks at how full it is). */
    private static memory?: WebAssembly.Memory;
    private static wasmMutex = new WasmMutex();
    stof: Stof;
    /** Why the engine trapped in this document (it can't be used again), or null. */
    crashed: string | null = null;
    /** Whether dispose() was called (the document can't be used again). */
    disposed = false;
    /**
     * The library functions added with lib(), by "Library.name". The engine only holds a function that looks them
     * up through a weak reference to this document, so a function that refers back to the document (as most do)
     * doesn't keep it alive: a document you stop using is garbage collected, and its engine memory freed with it.
     */
    private libFuncs = new Map<string, LibEntry>();
    /** Whether allowHttp() was called (clone() gives the copy its own Http functions). */
    private httpAllowed = false;
    private privateNetwork = false;
    /** Hosts Http.fetch may reach (null: any public host). */
    private httpHosts: Set<string> | null = null;
    /** Keys for HTTP requests (secret()), by name: document code only sees their placeholders. */
    private keys = new Map<string, HostKey>();
    /** Streamed bodies open in this document (Http.stream). */
    private streams = new HostStreams();
    /**
     * This document's calls take turns at their waits: a call holds it from start to end, except while it only waits
     * (Ex. on the network, a timer, or a host promise), so what a call does between waits is whole.
     */
    private callGate = new WasmMutex();
    /** The call whose step is running (a stream it opens closes when it's over). */
    private activeCall: number | null = null;
    /** Providers this host runs for the AI package (aiProvider), and their calls in progress. */
    private aiHost: AiHost | null = null;
    /** Whether the AI package is loaded (ai()). */
    private aiRegistered = false;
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
        const loading = data ? init({ module_or_path: data }) : init();
        StofDoc.initialized = loading.then((wasm) => {
            StofDoc.memory = wasm.memory;
            stofWakeListener(wakeSleepers); // calls that only wait sleep until what they wait on is set (see drive)
            return wasm;
        });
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
    constructor(stof: Stof = newEngine()) {
        this.stof = guardStof(stof, this);
    }


    /**
     * Run a task to the end, one step at a time. Each step holds the engine's gate (one document runs in the engine at
     * a time), and a busy call yields to the event loop every 20 ms so host promises and timers run. The call also
     * holds this document's gate, except while it only waits (Ex. on the network, a timer, or a host promise): other
     * calls on the document run then, and nothing cuts into what a call does between waits (Ex. the middle of
     * `self.count += 1`). A call that only waits sleeps until what it waits on happens (sleepUntilWoken): nothing
     * polls, and it goes on as soon as it can. A library function can call back into this document with the async methods
     * (await doc.call(..)): its call runs while this one waits for the function's promise.
     * Each step is a synchronous call into the engine, so a trap fails this call (guardStof) instead of escaping.
     * A call that returns leaves the streams it opened open for later calls (Ex. ai.forward, then ai.forward_next
     * with doc.iterate); those of a call that failed or was stopped (`stopped`) close with it.
     */
    private async drive<T>(task: StofTask, finish: (task: StofTask) => T, stopped: () => boolean = () => false): Promise<T> {
        const owner = ++StofDoc.callCount;
        let returned = false;
        let holding = false; // this document's gate
        let rested = false; // it just slept: it gave the event loop its turn already
        try {
            for (;;) {
                try {
                    if (!holding) { await this.callGate.acquire(); holding = true; }
                    await StofDoc.wasmMutex.acquire();
                } catch (error) {
                    this.stof.fail(task, `the host's call gate failed to acquire: ${error instanceof Error ? error.message : String(error)}`);
                    break;
                }
                let status: number;
                let idle = false;
                let waits: TaskWaits | null = null;
                try {
                    this.activeCall = owner;
                    status = this.stof.step(task);
                    if (status !== 0) idle = this.stof.idle(task);
                    if (idle) waits = this.stof.waits(task) as TaskWaits;
                } finally {
                    this.activeCall = null;
                    StofDoc.wasmMutex.release();
                }
                if (status === 0) break;
                if (idle) {
                    // only waiting: the document's other calls get a turn, and this one sleeps until it wakes
                    holding = false;
                    this.callGate.release();
                    await sleepUntilWoken(waits!);
                    rested = true;
                } else if (status === 2 && !rested) {
                    await yieldToEventLoop(); // busy for 20 ms: host promises and timers run
                } else {
                    // its first step after sleeping says to yield (its 20 ms count started before it slept): it
                    // already did, and the count starts over now
                    rested = false;
                }
            }
            const result = finish(task);
            returned = !stopped();
            return result;
        } finally {
            if (holding) this.callGate.release();
            if (returned) {
                this.streams.release(owner); // the document's now, for later calls to read
                this.aiHost?.release(owner); // and its AI providers' calls
            } else {
                this.streams.closeOwned(owner); // a call that failed or was stopped: its streams close with it
                this.aiHost?.closeOwned(owner); // and so do its AI providers' calls
            }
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
        this.addLib(library, name, func, is_async ?? func.constructor.name === "AsyncFunction", params, false);
    }


    /** Add a library function (lib), or one of this SDK's for the document (host: see LibEntry). */
    // deno-lint-ignore ban-types
    private addLib(library: string, name: string, func: Function, async_fn: boolean, params: string[] | undefined, host: boolean) {
        const docid = this.stof.docid();
        const key = `${library}.${name}`;
        this.libFuncs.set(key, { library, name, func, isAsync: async_fn, params, host });
        // what the engine holds: no reference to this document (or to func), only a weak one (see libFuncs)
        const doc = new WeakRef(this);
        const dispatch = function (this: unknown, ...args: unknown[]) {
            const target = doc.deref()?.libFuncs.get(key);
            if (!target) throw disposedError();
            return target.func.apply(this, args);
        };
        const stofFunc = new StofFunc(docid, library, name, dispatch, async_fn);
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
        this.httpAllowed = true;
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
            keys: (name: string) => this.keys.get(name),
        };
        const hostFetch = (...args: unknown[]) => (stofFetch as Function)(network, ...args);
        this.addLib('Http', 'fetch', hostFetch, true, ['url', 'method', 'body', 'headers', 'timeout', 'query', 'bearer', 'max', 'sign'], true);
        // the call opening a stream is the one whose step is running now (this runs before any await)
        const hostStream = (...args: unknown[]) => (stofStream as Function)(network, this.streams, this.activeCall, ...args);
        this.addLib('Http', 'stream', hostStream, true, ['url', 'method', 'body', 'headers', 'timeout', 'query', 'bearer', 'max', 'idle', 'sign'], true);
        this.addLib('Http', 'next', (response: unknown, mode: string | null = null) => stofNext(this.streams, response, mode), true, ['response', 'mode'], true);
        this.addLib('Http', 'close', (response: unknown) => { const id = streamId(response); return id !== null && this.streams.close(id); }, false, ['response'], true);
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


    /**
     * Add a model provider that runs here, for the @formata/ai package: a provider with `'adapter': 'host'` (and
     * `'host': name`, or the same name) calls it. It gets the call (the request as the hooks left it, in the
     * package's common format) and gives the events as they arrive, so the package's hooks, tools, retries, and
     * agents work with it as with any other provider. For providers the package has no adapter for, a vendor's SDK,
     * or requests that need signing (Ex. AWS SigV4). A thrown error is the kind 'server'; yield an error event
     * (`{ type: 'error', error: { kind, message, retry } }`) to say more. Calling it again with a name replaces it.
     * The first call gives the document the AiHost library (open, next, close), which the host adapter uses.
     * Ex. doc.aiProvider('local', async function* (call) { yield { type: 'text', text: 'hi' }; yield { type: 'stop', stop: 'end' }; })
     */
    aiProvider(name: string, provider: AiProvider): void {
        if (!this.aiHost) {
            const host = new AiHost(() => this.activeCall);
            this.addLib('AiHost', 'open', (name: string, call: unknown) => host.open(name, call), true, ['name', 'call'], true);
            this.addLib('AiHost', 'next', (handle: number) => host.next(handle), true, ['handle'], true);
            this.addLib('AiHost', 'close', (handle: number) => host.close(handle), false, ['handle'], true);
            this.aiHost = host;
        }
        this.aiHost.set(name, provider);
    }


    /**
     * Give this document the AI package (@formata/ai: the Ai type, McpServer, and the adapters; see its README), so
     * its code can use them: as the root object AiPackage now, and with `import '@formata/ai'` in what you parse after
     * (a document has it once). The package ships with this SDK, compiled, and is imported only when this is first
     * called (a module of its own, so bundlers split it off): nothing to install or fetch, in browsers too. Call it
     * before parsing code that uses its types.
     * Ex. const doc = await StofDoc.new(); await doc.ai(); doc.parse(`Ai ai: {}`);
     */
    async ai(): Promise<void> {
        if (this.aiRegistered) return;
        const { aiBstf } = await import('./ai_bstf.js');
        this.stof.registerPackage('formata/ai', Uint8Array.from(atob(aiBstf), (c) => c.charCodeAt(0)));
        this.aiRegistered = true;
        this.parse("import '@formata/ai' as AiPackage;");
    }


    /**
     * Log in to an MCP server with OAuth (for the @formata/ai package's McpServer), and give the document the access
     * token as the key `options.secret` for that server's host. You open the browser: `authorize(url)` shows the
     * login page and gives back the URL the browser was sent back to (Ex. from a local server at `redirectUri`). It
     * finds the server's authorization server, gets a client id (`clientId` as given, a Client ID Metadata Document,
     * or registration), logs in with PKCE, checks the answer, and gets the tokens. Keep what it gives (it's secret) to
     * refresh with mcpRefresh. Ex. after an McpServer call fails with the kind 'auth', pass its `challenge`.
     */
    async mcpLogin(options: McpLoginOptions): Promise<McpTokens> {
        return await mcpLogin(options, (name, key, hosts) => this.secret(name, key, hosts));
    }


    /** Get a new access token with the refresh token in `tokens` (mcpLogin's), as the key `secret`. */
    async mcpRefresh(secret: string, tokens: McpTokens): Promise<McpTokens> {
        return await mcpRefresh(secret, tokens, (name, key, hosts) => this.secret(name, key, hosts));
    }


    /**
     * Open a keyring (StofDoc.sealKeyring, or Keyring::seal in Stof) with any one of these unlock keys, and give this
     * document its keys as secret() does: code uses them with Http.secret(name), for their own hosts only, and never
     * sees them. Returns the keys' names. Throws when none of the unlock keys opens it.
     * Ex. doc.keyring(process.env.STOF_KEYRING, unlockKeys)
     */
    keyring(keyring: string, unlock: string | string[]): string[] {
        const keys = JSON.parse(stofOpenKeyring(keyring, typeof unlock === 'string' ? [unlock] : unlock)) as Record<string, { key: string; hosts: string[] }>;
        for (const [name, entry] of Object.entries(keys)) this.secret(name, entry.key, entry.hosts);
        return Object.keys(keys);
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
     * - `writes` (paths, or types as "<Name>"): objects its code may change too (and read), looked up like `reads`.
     * - `hosts`: its Http.fetch reaches only these hosts (your allowHttp list still applies). `[]`: no network.
     * - `libs`: its code calls only these libraries (Ex. ['Std', 'Str', 'Http']), your own (doc.lib(...)) included,
     *   so code from somewhere else can't use a function you gave the document. `[]`: no library calls.
     * - `time` (ms): its code runs for at most this long each time it's entered, on top of the call's own limit.
     * - `memory` (bytes, Ex. 10_000_000): the most memory it may use, what it keeps from one call to the next included
     *   (setMaxMemory's limit starts over with each call, so code that keeps a little more each time can still fill the
     *   engine's memory, which every document in it shares). Code that goes over fails, and a part that already holds
     *   more can't run until something outside it drops some of that. An estimate. Give `reads` or `writes` too.
     * - `calls` (function paths, Ex. ['link.request']): gates, its only way to anything else. Its code may call these
     *   functions, which run unconfined, as themselves. Hand them in as values first (a field made in the part:
     *   doc.parse('api: { request: root.link.request }', 'stof', path)), then seal once with everything.
     *
     * Ex. doc.seal('<Engine>', { publicKey: ENGINE_KEY, signature: ENGINE_SIGNATURE })
     * Ex. doc.seal('plugins.weather', { removable: true, reads: ['inputs'], hosts: ['api.weather.example'], libs: ['Std', 'Str', 'Http'], time: 2000, memory: 10_000_000 })
     */
    seal(path: string, options: { fields?: boolean, digest?: string, publicKey?: string, signature?: string, removable?: boolean, reads?: string[], writes?: string[], hosts?: string[], libs?: string[], time?: number, memory?: number, calls?: string[] } = {}): string {
        return this.stof.seal(path, options.fields ?? false, options.digest, options.publicKey, options.signature, options.removable ?? false, options.reads, options.hosts, options.libs, options.time, options.calls, options.writes, options.memory);
    }


    /**
     * How an object (a path, or a type as "<Name>") is sealed, or null when it isn't: the `part` that was sealed
     * (its path: this object, or one around it), `fields` (frozen), `removable`, and `confined` (one { reads, writes,
     * hosts, libs, time, memory, calls } per confinement its code runs under; empty when it isn't confined).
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
     * A new unlock key for keyrings (AGE-SECRET-KEY-PQ-1..., an age post-quantum identity). Keep it apart from the
     * keyring, and seal keyrings to StofDoc.unlockPublic(key). The same as Keyring::generate() in Stof.
     */
    static unlockKey(): string {
        return stofUnlockKey();
    }


    /** The public half (age1pq1...) of an unlock key: what a keyring is sealed to. It can't open anything. */
    static unlockPublic(unlock: string): string {
        return stofUnlockPublic(unlock);
    }


    /**
     * Seal keys into a keyring (one line of text, `stof-keyring-1:...`) that any one of these unlock keys opens:
     * `recipients` are their public halves (StofDoc.unlockPublic), and `keys` has each key by name with the hosts it
     * may go to. Seal where the keys already are, so they never pass through whoever keeps the unlock keys.
     * Ex. StofDoc.sealKeyring([publicHalf], { openai: { key: process.env.OPENAI_API_KEY, hosts: ['api.openai.com'] } })
     */
    static sealKeyring(recipients: string | string[], keys: Record<string, { key: string; hosts: string[] }>): string {
        return stofSealKeyring(typeof recipients === 'string' ? [recipients] : recipients, JSON.stringify(keys));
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
     * Call a Stof function again and again, giving each value it returns as it comes, until it returns null: a call's
     * output as it arrives (Ex. `ai.forward_next`, server-sent event text to write as it is). Stopping early (a
     * `break`, a `return`, or an error) calls `options.close` with the same arguments, when given, so what the call
     * holds is freed (Ex. 'ai.forward_close'). `options.timeout` (ms, null for none) is each call's time limit in
     * place of the document's max execution time (Ex. for a model that pauses to think).
     * Ex. for await (const chunk of doc.iterate('ai.forward_next', [call], { close: 'ai.forward_close' })) res.write(chunk);
     */
    async *iterate(path: string, args: unknown[] = [], options: { close?: string, timeout?: number | null } = {}): AsyncGenerator<unknown, void, undefined> {
        const step = (fn: string) => 'timeout' in options
            ? this.procCall(fn, args, { timeout: options.timeout }).result
            : this.call(fn, ...args);
        let done = false;
        try {
            while (true) {
                const value = await step(path);
                if (value === null || value === undefined) {
                    done = true;
                    return;
                }
                yield value;
            }
        } finally {
            if (!done && options.close) await step(options.close);
        }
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
        this.pendingCalls.set(id, true); // stopped (not started yet: stopped as it starts)
        this.stof.exit(id);
        wakeAllSleepers(); // it may be asleep, waiting: it ends at its next step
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
                return await this.drive(task, (task) => this.stof.result(task), () => this.pendingCalls.get(id) === true);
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
     * Free the document's engine memory now, and close its open streams and AI provider calls. A document you stop
     * using is freed when it's garbage collected, but the garbage collector doesn't see WebAssembly memory and may
     * wait: dispose a short-lived document (or declare it with `using`) when you're done with it, especially in a
     * loop. Using the document after this throws; disposing it again does nothing.
     */
    dispose(): void {
        if (this.disposed) return;
        this.stof.free();
        this.disposed = true;
        this.streams.closeAll();
        this.aiHost?.closeAll();
        this.libFuncs.clear();
        this.keys.clear();
    }


    /** `using doc = await StofDoc.new()` disposes the document at the end of its scope (see dispose()). */
    [Symbol.dispose](): void {
        this.dispose();
    }


    /**
     * A copy of this document that's its own: the same objects and data (a change to one never shows in the other),
     * sealed the same, with the same limits and settings, network access and keys, AI package and providers, and
     * library functions. Your library functions are shared, not copied: one that refers to this document still does.
     */
    async clone(): Promise<StofDoc> {
        await initStof();
        const doc = new StofDoc(this.stof.copy());
        doc.aiRegistered = this.aiRegistered;
        doc.privateNetwork = this.privateNetwork;
        for (const [name, key] of this.keys) doc.keys.set(name, { key: key.key, hosts: new Set(key.hosts) });
        if (this.httpAllowed) {
            doc.allowHttp();
            doc.httpHosts = this.httpHosts ? new Set(this.httpHosts) : null;
        }
        for (const [name, provider] of this.aiHost?.entries() ?? []) doc.aiProvider(name, provider);
        for (const entry of this.libFuncs.values()) {
            if (!entry.host) doc.addLib(entry.library, entry.name, entry.func, entry.isAsync, entry.params, false);
        }
        return doc;
    }
}
