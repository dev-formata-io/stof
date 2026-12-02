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

// Logging in to an MCP server with OAuth (StofDoc.mcpLogin), as the MCP authorization spec says: find the server's
// authorization server (protected resource metadata, then its metadata), get a client id (pre-registered, a Client ID
// Metadata Document, or dynamic registration), send the user to log in with PKCE, check the answer (state and issuer),
// and trade the code for tokens. The host's part is the browser: `authorize` opens the login page and gives back the
// URL the browser came back to.


/** What mcpLogin needs. */
export interface McpLoginOptions {
    /** The MCP server's endpoint (Ex. 'https://mcp.example.com/mcp'): the resource a token is asked for. */
    server: string;
    /** The key's name: the document's McpServer has `key: name`, and the token is given as that key for the server. */
    secret: string;
    /** Where the authorization server sends the browser back (Ex. 'http://127.0.0.1:8765/callback'). */
    redirectUri: string;
    /** Open the login page (the URL), and give back the URL the browser was sent back to (with the code). */
    authorize: (url: string) => Promise<string>;
    /** The `challenge` from an McpServer's auth error (its WWW-Authenticate parameters), if you have one. */
    challenge?: Record<string, unknown> | null;
    /** A client id registered with the authorization server, or an https URL to your Client ID Metadata Document. */
    clientId?: string;
    /** The secret of a pre-registered confidential client. */
    clientSecret?: string;
    /** The name dynamic registration gives your client (Ex. your app's). Stof by default. */
    clientName?: string;
    /** The scopes to ask for (space separated). By default the challenge's, or else what the server lists. */
    scope?: string;
}


/** What mcpLogin and mcpRefresh give: the tokens, and what refreshing needs. Keep it (it's secret) to refresh later. */
export interface McpTokens {
    accessToken: string;
    tokenType: string;
    refreshToken: string | null;
    /** When the access token expires (ms since 1970), or null when the server didn't say. */
    expiresAt: number | null;
    scope: string | null;
    /** The server (the resource), its authorization server, and the client: for refreshing. */
    resource: string;
    issuer: string;
    tokenEndpoint: string;
    clientId: string;
    clientSecret: string | null;
}


type Json = Record<string, any>;


/**
 * The canonical URI of an MCP server, for the `resource` parameter: lowercase scheme and host, no fragment, and no
 * trailing slash (RFC 8707).
 */
export function canonicalResource(server: string): string {
    const url = new URL(server);
    url.hash = '';
    let text = `${url.protocol.toLowerCase()}//${url.host.toLowerCase()}${url.pathname}${url.search}`;
    if (text.endsWith('/') && url.pathname === '/' && !url.search) text = text.slice(0, -1);
    return text;
}


/** Log in to an MCP server (see McpLoginOptions); `setSecret` gives the document the access token as a key. */
export async function mcpLogin(options: McpLoginOptions, setSecret: (name: string, key: string, hosts: string[]) => void): Promise<McpTokens> {
    const challenge = options.challenge ?? await probe(options.server);
    const protectedResource = await resourceMetadata(options.server, challenge?.resource_metadata as string | undefined);
    const resource = resourceOf(options.server, protectedResource);
    const issuer = (protectedResource.authorization_servers ?? [])[0];
    if (typeof issuer !== 'string') throw new Error(`the MCP server's metadata names no authorization server`);
    const metadata = await authorizationMetadata(issuer);
    const methods: unknown = metadata.code_challenge_methods_supported;
    if (!Array.isArray(methods) || !methods.includes('S256')) {
        throw new Error(`the authorization server ${issuer} doesn't say it supports PKCE (S256), so the login can't be made safe`);
    }

    const client = await clientFor(options, metadata);
    const verifier = randomText(64);
    const state = randomText(32);
    const scope = options.scope ?? (challenge?.scope as string | undefined) ?? scopesOf(protectedResource);
    const url = new URL(metadata.authorization_endpoint);
    url.searchParams.set('response_type', 'code');
    url.searchParams.set('client_id', client.id);
    url.searchParams.set('redirect_uri', options.redirectUri);
    url.searchParams.set('code_challenge', await challengeOf(verifier));
    url.searchParams.set('code_challenge_method', 'S256');
    url.searchParams.set('state', state);
    url.searchParams.set('resource', resource);
    if (scope) url.searchParams.set('scope', scope);

    const back = new URL(await options.authorize(url.toString()));
    const params = back.searchParams;
    // the issuer first (RFC 9207): an answer from another authorization server isn't acted on, error or not
    const iss = params.get('iss');
    if (iss !== null && iss !== metadata.issuer) throw new Error(`the login answered from '${iss}', not '${metadata.issuer}'`);
    if (iss === null && metadata.authorization_response_iss_parameter_supported === true) throw new Error(`the login's answer didn't say who sent it (iss), which ${metadata.issuer} promises to`);
    if (params.get('state') !== state) throw new Error(`the login's answer isn't for this login (its state doesn't match)`);
    if (params.get('error')) throw new Error(`the login failed: ${params.get('error')}${params.get('error_description') ? ` (${params.get('error_description')})` : ''}`);
    const code = params.get('code');
    if (!code) throw new Error(`the login's answer has no code`);

    const tokens = await tokenRequest(metadata.token_endpoint, client.id, client.secret, {
        grant_type: 'authorization_code',
        code,
        redirect_uri: options.redirectUri,
        code_verifier: verifier,
        resource,
    });
    const result = tokensOf(tokens, resource, metadata.issuer, metadata.token_endpoint, client.id, client.secret, null);
    setSecret(options.secret, result.accessToken, [new URL(options.server).host]);
    return result;
}


/** Trade a refresh token for a new access token (the document gets it as the key `secret`). */
export async function mcpRefresh(secret: string, tokens: McpTokens, setSecret: (name: string, key: string, hosts: string[]) => void): Promise<McpTokens> {
    if (!tokens.refreshToken) throw new Error(`there's no refresh token: log in again`);
    const answer = await tokenRequest(tokens.tokenEndpoint, tokens.clientId, tokens.clientSecret, {
        grant_type: 'refresh_token',
        refresh_token: tokens.refreshToken,
        resource: tokens.resource,
    });
    const result = tokensOf(answer, tokens.resource, tokens.issuer, tokens.tokenEndpoint, tokens.clientId, tokens.clientSecret, tokens.refreshToken);
    setSecret(secret, result.accessToken, [new URL(tokens.resource).host]);
    return result;
}


/** An MCP request without a token, for the server's challenge (a 401 with WWW-Authenticate), or null. */
async function probe(server: string): Promise<Record<string, string> | null> {
    const response = await fetch(server, {
        method: 'POST',
        headers: { 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': '2026-07-28', 'mcp-method': 'server/discover' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'server/discover', params: {} }),
    });
    await response.body?.cancel();
    if (response.status !== 401 && response.status !== 403) return null;
    return parseChallenge(response.headers.get('www-authenticate') ?? '');
}


/** The Bearer challenge's parameters in a WWW-Authenticate header (names lowercase), or null. */
export function parseChallenge(header: string): Record<string, string> | null {
    let found: Record<string, string> | null = null;
    let inside = false;
    const pattern = /\s*([^\s=,]+)(?:\s*=\s*("(?:[^"\\]|\\.)*"|[^\s,]*))?\s*,?/g;
    let match: RegExpExecArray | null;
    while ((match = pattern.exec(header)) !== null && match[0] !== '') {
        const [, name, value] = match;
        if (value === undefined) {
            if (found && inside) return found;
            inside = name.toLowerCase() === 'bearer';
            if (inside) found = {};
        } else if (inside && found) {
            found[name.toLowerCase()] = value.startsWith('"') ? value.slice(1, -1).replace(/\\(.)/g, '$1') : value;
        }
    }
    return found;
}


/** The server's protected resource metadata (RFC 9728): from the challenge's URL, or the well-known URLs in order. */
async function resourceMetadata(server: string, fromChallenge?: string): Promise<Json> {
    const url = new URL(server);
    const tried: string[] = fromChallenge ? [fromChallenge] : [];
    if (!fromChallenge) {
        if (url.pathname !== '/' && url.pathname !== '') tried.push(`${url.origin}/.well-known/oauth-protected-resource${url.pathname.replace(/\/$/, '')}`);
        tried.push(`${url.origin}/.well-known/oauth-protected-resource`);
    }
    for (const at of tried) {
        const json = await getJson(at);
        if (json) return json;
    }
    throw new Error(`no protected resource metadata for ${server} (tried ${tried.join(', ')})`);
}


/**
 * The resource a token is asked for: the server's metadata names it (RFC 9728), and it must be this server, or a
 * part of its URL above it (Ex. 'https://mcp.example.com' for 'https://mcp.example.com/mcp').
 */
function resourceOf(server: string, metadata: Json): string {
    const canonical = canonicalResource(server);
    if (typeof metadata.resource !== 'string') return canonical;
    const named = canonicalResource(metadata.resource);
    if (named !== canonical && !canonical.startsWith(named.endsWith('/') ? named : `${named}/`)) {
        throw new Error(`the protected resource metadata is for '${metadata.resource}', not ${server}`);
    }
    return named;
}


/** The authorization server's metadata (RFC 8414, or OpenID Connect Discovery), from the well-known URLs in order. */
async function authorizationMetadata(issuer: string): Promise<Json> {
    const url = new URL(issuer);
    const path = url.pathname.replace(/\/$/, '');
    const tried = path
        ? [`${url.origin}/.well-known/oauth-authorization-server${path}`, `${url.origin}/.well-known/openid-configuration${path}`, `${url.origin}${path}/.well-known/openid-configuration`]
        : [`${url.origin}/.well-known/oauth-authorization-server`, `${url.origin}/.well-known/openid-configuration`];
    for (const at of tried) {
        const json = await getJson(at);
        if (!json) continue;
        // a document for another issuer isn't used (RFC 8414 3.3)
        if (json.issuer !== issuer) throw new Error(`the metadata at ${at} is for '${json.issuer}', not '${issuer}'`);
        if (typeof json.authorization_endpoint !== 'string' || typeof json.token_endpoint !== 'string') throw new Error(`the metadata at ${at} has no authorization or token endpoint`);
        return json;
    }
    throw new Error(`no authorization server metadata for ${issuer} (tried ${tried.join(', ')})`);
}


/** The client id to log in with: pre-registered, a Client ID Metadata Document, or dynamic registration. */
async function clientFor(options: McpLoginOptions, metadata: Json): Promise<{ id: string; secret: string | null }> {
    const given = options.clientId;
    if (given && !given.startsWith('https://')) return { id: given, secret: options.clientSecret ?? null };
    if (given && metadata.client_id_metadata_document_supported === true) return { id: given, secret: null };
    if (typeof metadata.registration_endpoint === 'string') {
        const local = /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(options.redirectUri).hostname);
        const response = await fetch(metadata.registration_endpoint, {
            method: 'POST',
            headers: { 'content-type': 'application/json', accept: 'application/json' },
            body: JSON.stringify({
                client_name: options.clientName ?? 'Stof',
                redirect_uris: [options.redirectUri],
                grant_types: ['authorization_code', 'refresh_token'],
                response_types: ['code'],
                token_endpoint_auth_method: 'none',
                application_type: local ? 'native' : 'web',
            }),
        });
        const json = await response.json().catch(() => null) as Json | null;
        if (!response.ok || typeof json?.client_id !== 'string') {
            throw new Error(`registering with ${metadata.issuer} failed (${response.status}${json?.error ? `: ${json.error}${json.error_description ? `, ${json.error_description}` : ''}` : ''})`);
        }
        return { id: json.client_id, secret: typeof json.client_secret === 'string' ? json.client_secret : null };
    }
    throw new Error(given
        ? `${metadata.issuer} doesn't take Client ID Metadata Documents or registration: give a client id registered with it`
        : `${metadata.issuer} doesn't take registration: give a client id registered with it (or a Client ID Metadata Document URL, if it takes them)`);
}


/** A token request (form-encoded), with the client's secret as basic auth when it has one. */
async function tokenRequest(endpoint: string, clientId: string, clientSecret: string | null, fields: Record<string, string>): Promise<Json> {
    const body = new URLSearchParams(fields);
    const headers: Record<string, string> = { 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json' };
    if (clientSecret) headers.authorization = `Basic ${btoa(`${encodeURIComponent(clientId)}:${encodeURIComponent(clientSecret)}`)}`;
    else body.set('client_id', clientId);
    const response = await fetch(endpoint, { method: 'POST', headers, body: body.toString() });
    const json = await response.json().catch(() => null) as Json | null;
    if (!response.ok || typeof json?.access_token !== 'string') {
        throw new Error(`the token request failed (${response.status}${json?.error ? `: ${json.error}${json.error_description ? `, ${json.error_description}` : ''}` : ''})`);
    }
    return json;
}


function tokensOf(json: Json, resource: string, issuer: string, tokenEndpoint: string, clientId: string, clientSecret: string | null, refreshToken: string | null): McpTokens {
    return {
        accessToken: json.access_token,
        tokenType: json.token_type ?? 'Bearer',
        refreshToken: typeof json.refresh_token === 'string' ? json.refresh_token : refreshToken,
        expiresAt: typeof json.expires_in === 'number' ? Date.now() + json.expires_in * 1000 : null,
        scope: typeof json.scope === 'string' ? json.scope : null,
        resource,
        issuer,
        tokenEndpoint,
        clientId,
        clientSecret,
    };
}


async function getJson(url: string): Promise<Json | null> {
    try {
        const response = await fetch(url, { headers: { accept: 'application/json' } });
        if (!response.ok) { await response.body?.cancel(); return null; }
        return await response.json() as Json;
    } catch {
        return null;
    }
}


function scopesOf(metadata: Json): string | undefined {
    const scopes = metadata.scopes_supported;
    return Array.isArray(scopes) && scopes.length > 0 ? scopes.join(' ') : undefined;
}


/** Random URL-safe text (for the PKCE verifier and the state). */
function randomText(length: number): string {
    const bytes = new Uint8Array(length);
    crypto.getRandomValues(bytes);
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'; // 64: no bias
    return Array.from(bytes, (byte) => alphabet[byte % alphabet.length]).join('');
}


/** The PKCE challenge for a verifier: base64url(SHA-256(verifier)). */
async function challengeOf(verifier: string): Promise<string> {
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier)));
    return btoa(String.fromCharCode(...digest)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}
