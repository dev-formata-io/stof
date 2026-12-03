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

// For the live checks: the package loaded into a document in memory (official/ai zipped as a .pkg, the way `stof pkg`
// makes one), so they take the same path an app does; and a small check runner.

import { readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));

/** The repo's root. */
export const repo = path.resolve(here, '../../..');


/*****************************************************************************
 * The package, zipped in memory (stored, no compression).
 *****************************************************************************/

const CRC_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
        let c = n;
        for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        table[n] = c >>> 0;
    }
    return table;
})();

function crc32(bytes: Uint8Array): number {
    let crc = 0xffffffff;
    for (const byte of bytes) crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
}

/** A zip of files (name, bytes), stored. */
export function zip(files: [string, Uint8Array][]): Uint8Array {
    const parts: Uint8Array[] = [];
    const central: Uint8Array[] = [];
    let offset = 0;
    for (const [name, data] of files) {
        const nameBytes = new TextEncoder().encode(name);
        const crc = crc32(data);
        const local = new DataView(new ArrayBuffer(30));
        local.setUint32(0, 0x04034b50, true);
        local.setUint16(4, 20, true);
        local.setUint32(14, crc, true);
        local.setUint32(18, data.length, true);
        local.setUint32(22, data.length, true);
        local.setUint16(26, nameBytes.length, true);
        parts.push(new Uint8Array(local.buffer), nameBytes, data);
        const entry = new DataView(new ArrayBuffer(46));
        entry.setUint32(0, 0x02014b50, true);
        entry.setUint16(4, 20, true);
        entry.setUint16(6, 20, true);
        entry.setUint32(16, crc, true);
        entry.setUint32(20, data.length, true);
        entry.setUint32(24, data.length, true);
        entry.setUint16(28, nameBytes.length, true);
        entry.setUint32(42, offset, true);
        central.push(new Uint8Array(entry.buffer), nameBytes);
        offset += 30 + nameBytes.length + data.length;
    }
    const size = central.reduce((total, part) => total + part.length, 0);
    const end = new DataView(new ArrayBuffer(22));
    end.setUint32(0, 0x06054b50, true);
    end.setUint16(8, files.length, true);
    end.setUint16(10, files.length, true);
    end.setUint32(12, size, true);
    end.setUint32(16, offset, true);
    const all = [...parts, ...central, new Uint8Array(end.buffer)];
    const out = new Uint8Array(all.reduce((total, part) => total + part.length, 0));
    let at = 0;
    for (const part of all) { out.set(part, at); at += part.length; }
    return out;
}

/** The package's files, as `stof pkg` would take them (its include list, without the tests). */
export function packageFiles(dir: string): [string, Uint8Array][] {
    const include = [/^pkg\.stof$/, /^ai\.stof$/, /^mcp\.stof$/, /^intent\.stof$/, /^adapters\/[^/]+\.stof$/];
    const out: [string, Uint8Array][] = [];
    const walk = (at: string) => {
        for (const name of readdirSync(at)) {
            const full = path.join(at, name);
            if (statSync(full).isDirectory()) { walk(full); continue; }
            const relative = path.relative(dir, full).split(path.sep).join('/');
            if (include.some((pattern) => pattern.test(relative))) out.push([relative, readFileSync(full)]);
        }
    };
    walk(dir);
    return out;
}


/** Load the package into a document (in memory, like an app would). */
export function loadPackage(doc: { parse: (src: Uint8Array, format: string) => boolean }): void {
    doc.parse(zip(packageFiles(path.join(repo, 'official/ai'))), 'pkg');
}


/*****************************************************************************
 * Checks.
 *****************************************************************************/

let failed = 0;

/** Run a check: ok with its note (and how long it took), or FAIL with the error. */
export async function check(name: string, fn: () => Promise<string | void>): Promise<void> {
    const start = Date.now();
    try {
        const note = await fn();
        console.log(`ok    ${name} (${((Date.now() - start) / 1000).toFixed(1)}s)${note ? `\n      ${note}` : ''}`);
    } catch (error) {
        failed += 1;
        console.log(`FAIL  ${name}\n      ${error instanceof Error ? error.message : String(error)}`);
    }
}

/** A check that's skipped (Ex. it needs a key that wasn't given). */
export function skip(name: string, why: string): void {
    console.log(`skip  ${name}\n      ${why}`);
}

export function assert(condition: unknown, message: string): asserts condition {
    if (!condition) throw new Error(message);
}

export const show = (value: unknown): string => JSON.stringify(value);

/** Say how the checks went, and exit with it. */
export function finish(): never {
    console.log(failed ? `\n${failed} failed` : '\nall passed');
    process.exit(failed ? 1 : 0);
}
