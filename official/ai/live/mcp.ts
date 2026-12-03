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

// Live checks of @formata/ai's MCP client against real MCP servers, from a TypeScript host. Build web/dist first (as
// for tests/js/check.mjs), then from the repo root:
//
//   node --experimental-strip-types official/ai/live/mcp.ts
//
// (Node 23.6 and later run .ts files without the flag.) With nothing set, it checks DeepWiki's public MCP server
// (https://mcp.deepwiki.com/mcp, free, no login): which revision it speaks, what it says about itself, its tools, and
// a tool call. Set these for more:
//
//   ANTHROPIC_API_KEY=...         an agent (Claude) that uses DeepWiki's tools
//   MCP_OAUTH_SERVER=https://...  an MCP server that needs an OAuth login (Ex. https://mcp.linear.app/mcp): it shows
//                                 the refusal and its challenge, logs in with doc.mcpLogin (your browser opens; log
//                                 in there), lists the server's tools with the token, and refreshes it
//   MCP_OAUTH_PORT=8765           the local port the login comes back to (http://127.0.0.1:PORT/callback)
//   MCP_CLIENT_ID=...             a client id registered with that server's authorization server, if it doesn't take
//                                 dynamic registration (or an https URL to your Client ID Metadata Document)
//
// Pass a dist folder to check another build.

import http from 'node:http';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { pathToFileURL } from 'node:url';
import { assert, check, finish, loadPackage, repo, show, skip } from './package.ts';

const KEY: string = process.env.ANTHROPIC_API_KEY ?? '';  // or paste it here while you run this
const MODEL: string = process.env.MODEL ?? 'claude-sonnet-5-5';
const OAUTH_SERVER: string = process.env.MCP_OAUTH_SERVER ?? '';
const OAUTH_PORT = Number(process.env.MCP_OAUTH_PORT ?? 8765);
const CLIENT_ID: string | undefined = process.env.MCP_CLIENT_ID || undefined;

const dist = path.resolve(process.argv[2] ?? path.join(repo, 'web/dist'));
const { StofDoc, initStof, toPlain } = await import(pathToFileURL(path.join(dist, 'doc.js')).href);
await initStof();

type Plain = Record<string, any>;


/*****************************************************************************
 * The document.
 *****************************************************************************/

const doc = await StofDoc.new();
doc.quiet(); // the checks report their own errors
doc.setMaxExecutionTime(5 * 60_000); // an agent with remote tools can take a while
loadPackage(doc);
doc.parse(`
    Ai ai: {}
    McpServer deepwiki: { url: 'https://mcp.deepwiki.com/mcp', prefix: 'wiki_' }
    McpServer guarded: {}

    #[init]
    fn providers() { self.ai.provider('anthropic', {'adapter': 'anthropic', 'key': 'anthropic'}); }

    desk: {
        #[ai-result]
        fn seen(ctx: obj, call: obj) { Live::tool(call.name, call.error, call.content); }
    }

    fn discover(server: obj) -> map { await server.discover() }
    fn state(server: obj) -> map { {'era': server.era, 'version': server.version, 'session': server.session != null} }
    fn tools(server: obj) -> list {
        const out = [];
        for (const tool in await server.tools()) out.push_back({'name': tool.get('name'), 'remote': tool.get('remote'), 'schema': tool.get('schema')});
        out
    }
    fn call(server: obj, name: str, args: map) -> map {
        const result = await server.call(name, args);
        {'text': <McpServer>.text(result), 'error': result.get('isError') == true}
    }
    fn agent(request: map) -> map {
        request.insert('tools', await self.deepwiki.tools());
        await self.ai.agent(request, self.desk)
    }
    fn refusal(server: obj) -> map {
        try {
            await server.tools();
        } catch (error: map) {
            return error;
        }
        {'kind': 'none'}
    }
    fn guard(url: str) { self.guarded.url = url; }
    fn use_key(name: str) { self.guarded.key = name; }
`);
doc.allowHttp(); // any public host: DeepWiki, Anthropic, and the OAuth server, if there is one
if (KEY) doc.secret('anthropic', KEY, ['api.anthropic.com']);

const deepwiki = doc.get('deepwiki');
const tools: Plain[] = [];
doc.lib('Live', 'tool', (name: string, error: boolean, content: string) => { tools.push({ name, error, content }); });


/*****************************************************************************
 * DeepWiki: a public server, no login.
 *****************************************************************************/

await check('DeepWiki: the revision it speaks, and what it says about itself', async () => {
    const info = toPlain(await doc.call('discover', deepwiki)) as Plain;
    const state = toPlain(await doc.call('state', deepwiki)) as Plain;
    assert(state.era === 'modern' || state.era === 'legacy', `era: ${show(state)}`);
    assert(Array.isArray(info.versions) && info.versions.length > 0, `versions: ${show(info)}`);
    return `${state.era} (${state.era === 'legacy' ? `MCP ${state.version}, ${state.session ? 'with' : 'no'} session` : 'MCP 2026-07-28'}); server ${show(info.server)}`;
});

await check('DeepWiki: its tools', async () => {
    const listed = toPlain(await doc.call('tools', deepwiki)) as Plain[];
    const names = listed.map((tool) => tool.remote);
    assert(names.includes('read_wiki_structure'), `tools: ${show(names)}`);
    assert(listed.every((tool) => tool.name === `wiki_${tool.remote}`), 'the prefix is on each name');
    assert(listed.every((tool) => tool.schema && tool.schema.type === 'object'), 'each has an input schema');
    return show(names);
});

await check('DeepWiki: a tool call', async () => {
    const result = toPlain(await doc.call('call', deepwiki, 'read_wiki_structure', { repoName: 'modelcontextprotocol/modelcontextprotocol' })) as Plain;
    assert(!result.error, `the tool failed: ${result.text}`);
    assert(typeof result.text === 'string' && result.text.length > 50, `text: ${show(result.text)}`);
    return `${result.text.length} characters: ${show(result.text.slice(0, 100))}...`;
});

if (KEY) {
    await check("an agent (Claude) with DeepWiki's tools", async () => {
        tools.length = 0;
        const run = toPlain(await doc.call('agent', {
            model: `anthropic/${MODEL}`,
            max_tokens: 1500,
            system: 'Answer from the wiki tools only. Keep it to a few sentences.',
            messages: [{ role: 'user', content: 'What are the main documentation topics for the modelcontextprotocol/modelcontextprotocol repository?' }],
        })) as Plain;
        assert(run.stop === 'end', `stop: ${run.stop} ${show(run.error)}`);
        assert(tools.length > 0 && tools.every((tool) => tool.name.startsWith('wiki_')), `it used the server's tools: ${show(tools.map((tool) => tool.name))}`);
        assert(tools.some((tool) => !tool.error), `a call worked: ${show(tools)}`);
        assert(run.text.length > 20, `text: ${show(run.text)}`);
        return `${tools.map((tool) => tool.name).join(', ')}; ${run.turns} turns; ${show(run.text.slice(0, 160))}...`;
    });
} else {
    skip("an agent (Claude) with DeepWiki's tools", 'set ANTHROPIC_API_KEY to run it');
}


/*****************************************************************************
 * A server that needs an OAuth login.
 *****************************************************************************/

/** The browser's part: open the login page, and wait for the authorization server to send it back here. */
function authorize(url: string): Promise<string> {
    return new Promise((resolve, reject) => {
        const server = http.createServer((req, res) => {
            const back = new URL(req.url ?? '/', `http://127.0.0.1:${OAUTH_PORT}`);
            if (back.pathname !== '/callback') { res.writeHead(404); res.end(); return; }
            res.writeHead(200, { 'content-type': 'text/html' });
            res.end('<p>Logged in. You can close this tab and go back to the terminal.</p>');
            server.close();
            resolve(back.toString());
        });
        server.on('error', reject);
        server.listen(OAUTH_PORT, '127.0.0.1', () => {
            console.log(`      log in here (it should open in your browser):\n      ${url}`);
            const opener = process.platform === 'win32' ? ['cmd', ['/c', 'start', '', url]] : process.platform === 'darwin' ? ['open', [url]] : ['xdg-open', [url]];
            try { spawn(opener[0] as string, opener[1] as string[], { stdio: 'ignore', detached: true }).unref(); } catch { /* open it yourself */ }
        });
        setTimeout(() => { server.close(); reject(new Error('no login within 5 minutes')); }, 5 * 60_000).unref();
    });
}

if (OAUTH_SERVER) {
    const guarded = doc.get('guarded');
    await doc.call('guard', OAUTH_SERVER);
    let challenge: Plain | null = null;
    let tokens: Plain | null = null;

    await check(`${OAUTH_SERVER}: without a login, a refusal that says how to log in`, async () => {
        const error = toPlain(await doc.call('refusal', guarded)) as Plain;
        assert(error.kind === 'auth', `the error: ${show(error)}`);
        assert(error.resource === OAUTH_SERVER, `resource: ${error.resource}`);
        challenge = error.challenge ?? null;
        return `${error.status}: ${error.message}; challenge ${show(challenge)}`;
    });

    await check(`${OAUTH_SERVER}: doc.mcpLogin (in your browser)`, async () => {
        tokens = await doc.mcpLogin({
            server: OAUTH_SERVER,
            secret: 'guarded',
            redirectUri: `http://127.0.0.1:${OAUTH_PORT}/callback`,
            authorize,
            challenge,
            clientId: CLIENT_ID,
            clientName: 'Stof live check',
        });
        const got = tokens as Plain;
        assert(typeof got.accessToken === 'string' && got.accessToken.length > 0, 'an access token');
        await doc.call('use_key', 'guarded'); // the server sends the key from now on
        return `client ${got.clientId}, scope ${show(got.scope)}, ${got.refreshToken ? 'with' : 'no'} refresh token, expires ${got.expiresAt ? new Date(got.expiresAt).toISOString() : 'not said'}`;
    });

    await check(`${OAUTH_SERVER}: its tools, with the token`, async () => {
        assert(tokens, 'logged in');
        const listed = toPlain(await doc.call('tools', guarded)) as Plain[];
        assert(listed.length > 0, 'some tools');
        const state = toPlain(await doc.call('state', guarded)) as Plain;
        return `${listed.length} tools (${state.era}): ${show(listed.slice(0, 8).map((tool) => tool.name))}${listed.length > 8 ? ' ...' : ''}`;
    });

    await check(`${OAUTH_SERVER}: doc.mcpRefresh`, async () => {
        assert(tokens, 'logged in');
        if (!(tokens as Plain).refreshToken) return 'the server gave no refresh token: nothing to check';
        tokens = await doc.mcpRefresh('guarded', tokens);
        const listed = toPlain(await doc.call('tools', guarded)) as Plain[];
        assert(listed.length > 0, 'the new token works');
        return 'a new access token, and it works';
    });
} else {
    skip('an MCP server that needs an OAuth login', 'set MCP_OAUTH_SERVER (Ex. https://mcp.linear.app/mcp) to run it; you log in in your browser');
}

finish();
