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

// AI on JavaScript hosts: providers the host runs for the @formata/ai package (StofDoc.aiProvider), and toPlain for
// reading what a call gives back.


/**
 * A value from Stof with its maps as plain objects, all the way down (Stof maps come to JavaScript as Map). Ex. a
 * response from `await doc.call('ai.chat', request)`, to read as `response.text`.
 */
export function toPlain(value: unknown): unknown {
    if (value instanceof Map) {
        const out: Record<string, unknown> = {};
        for (const [key, item] of value) out[String(key)] = toPlain(item);
        return out;
    }
    if (Array.isArray(value)) return value.map(toPlain);
    if (value instanceof Set) return Array.from(value, toPlain);
    return value;
}


/** A model call for a provider the host runs (`doc.aiProvider`), as the @formata/ai package's host adapter sends it. */
export interface AiCall {
    /** The provider's name (the one given to aiProvider). */
    provider: string;
    /** The model, without the provider's name. */
    model: string;
    /** Whether events are wanted as they arrive (the call has event hooks, or is read with ai.next). */
    stream: boolean;
    /** The request as the hooks left it, in the package's common format (see its README). */
    request: {
        model: string;
        system: string | null;
        messages: Record<string, unknown>[];
        tools: { name: string; description: string; schema: Record<string, unknown> }[];
        tool_choice?: string | null;
        max_tokens?: number | null;
        temperature?: number | null;
        top_p?: number | null;
        stop?: string | string[] | null;
        parallel?: boolean | null;
        options: Record<string, unknown>;
    };
}


/**
 * An event in the @formata/ai package's common format: start, text, thinking, tool_call, usage, stop, ..., or an
 * error (`{ type: 'error', error: { kind, message, retry } }`). See the package's README.
 */
export type AiEvent = { type: string; [field: string]: unknown };


/**
 * A provider the host runs (`doc.aiProvider`): takes the call, and gives its events as they arrive (an async
 * generator, or any iterable or async iterable, or a promise of one). A thrown error is the kind 'server'.
 */
export type AiProvider = (call: AiCall) => AsyncIterable<AiEvent> | Iterable<AiEvent> | Promise<AsyncIterable<AiEvent> | Iterable<AiEvent>>;


/** A provider's call in progress: its events, and the Stof call that opened it (it closes if that fails or is stopped; null once it's the document's). */
interface HostAiCall {
    events: AsyncIterator<AiEvent> | Iterator<AiEvent>;
    owner: number | null;
}


/**
 * The AiHost library a document gets from aiProvider: the package's host adapter calls open, next, and close to run
 * a model call with one of the document's providers. Each call is open until its events end, it's closed, or the
 * Stof call that opened it is over.
 */
export class AiHost {
    private providers = new Map<string, AiProvider>();
    private calls = new Map<number, HostAiCall>();
    private count = 0;

    /** `activeCall` gives the Stof call whose step is running (the one opening a call, so it owns it). */
    constructor(private activeCall: () => number | null) {}

    /** Add or replace a provider. */
    set(name: string, provider: AiProvider): void {
        this.providers.set(name, provider);
    }

    /** The providers, by name (a document's copy adds the same ones). */
    entries(): [string, AiProvider][] {
        return [...this.providers];
    }

    /** AiHost.open(name, call): start a call with a provider, giving its handle. */
    async open(name: string, call: unknown): Promise<number> {
        const owner = this.activeCall(); // read before any await: the call opening it
        const provider = this.providers.get(name);
        if (!provider) throw new Error(`there's no AI provider named '${name}': add it with doc.aiProvider('${name}', provider)`);
        const given = await provider(toPlain(call) as AiCall);
        const asyncEvents = (given as AsyncIterable<AiEvent>)[Symbol.asyncIterator];
        const events = asyncEvents ? asyncEvents.call(given) : (given as Iterable<AiEvent>)[Symbol.iterator]();
        this.count += 1;
        this.calls.set(this.count, { events, owner });
        return this.count;
    }

    /** AiHost.next(handle): the call's next event, or null once its events end. */
    async next(id: number): Promise<AiEvent | null> {
        const call = this.calls.get(id);
        if (!call) return null;
        try {
            const next = await call.events.next();
            if (!next.done) return next.value;
        } catch (error) {
            this.calls.delete(id);
            throw error;
        }
        this.calls.delete(id);
        return null;
    }

    /** AiHost.close(handle): stop a call (its iterator's return runs, Ex. a generator's finally). Whether it was open. */
    close(id: number): boolean {
        const call = this.calls.get(id);
        if (!call) return false;
        this.calls.delete(id);
        try {
            const done = call.events.return?.();
            if (done instanceof Promise) done.catch(() => {});
        } catch { /* closing is best effort */ }
        return true;
    }

    /** Close the calls a Stof call opened, once it's over. */
    /** Close everything open (the document was disposed). */
    closeAll(): void {
        for (const id of [...(this.calls.keys())]) this.close(id);
    }

    closeOwned(owner: number): void {
        for (const [id, call] of this.calls) {
            if (call.owner === owner) this.close(id);
        }
    }

    /** A call returned: the provider calls it opened are the document's now (open until over or closed). */
    release(owner: number): void {
        for (const call of this.calls.values()) {
            if (call.owner === owner) call.owner = null;
        }
    }
}
