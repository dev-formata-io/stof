#
# Copyright 2025 Formata, Inc. All rights reserved.
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#    http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# Logging in to an MCP server with OAuth (doc.mcp_login), as the MCP authorization spec says: find the server's
# authorization server (protected resource metadata, then its metadata), get a client id (pre-registered, a Client ID
# Metadata Document, or dynamic registration), send the user to log in with PKCE, check the answer (state and issuer),
# and trade the code for tokens. The host's part is the browser: `authorize` opens the login page and gives back the
# URL the browser came back to. Standard library only.

import base64
import hashlib
import json
import re
import secrets
import time
import urllib.error
import urllib.parse
import urllib.request


def canonical_resource(server):
    """The canonical URI of an MCP server (RFC 8707): lowercase scheme and host, no fragment or trailing slash."""
    url = urllib.parse.urlsplit(server)
    text = f"{url.scheme.lower()}://{url.netloc.lower()}{url.path}"
    if url.query:
        text += '?' + url.query
    if url.path == '/' and not url.query:
        text = text[:-1]
    return text


def parse_challenge(header):
    """The Bearer challenge's parameters in a WWW-Authenticate header (names lowercase), or None."""
    found = None
    inside = False
    for match in re.finditer(r'\s*([^\s=,]+)(?:\s*=\s*("(?:[^"\\]|\\.)*"|[^\s,]*))?\s*,?', header or ''):
        if match.group(0) == '':
            break
        name, value = match.group(1), match.group(2)
        if value is None:
            if found is not None and inside:
                return found
            inside = name.lower() == 'bearer'
            if inside:
                found = {}
        elif inside and found is not None:
            found[name.lower()] = re.sub(r'\\(.)', r'\1', value[1:-1]) if value.startswith('"') else value
    return found


def login(doc, server, secret, redirect_uri, authorize, challenge=None, client_id=None, client_secret=None, client_name='Stof', scope=None):
    if challenge is None:
        challenge = _probe(server)
    protected = _resource_metadata(server, (challenge or {}).get('resource_metadata'))
    resource = _resource_of(server, protected)
    issuers = protected.get('authorization_servers') or []
    if not issuers or not isinstance(issuers[0], str):
        raise ValueError("the MCP server's metadata names no authorization server")
    metadata = _authorization_metadata(issuers[0])
    methods = metadata.get('code_challenge_methods_supported')
    if not isinstance(methods, list) or 'S256' not in methods:
        raise ValueError(f"the authorization server {issuers[0]} doesn't say it supports PKCE (S256), so the login can't be made safe")

    client = _client_for(metadata, redirect_uri, client_id, client_secret, client_name)
    verifier = _random_text(64)
    state = _random_text(32)
    scope = scope or (challenge or {}).get('scope') or _scopes_of(protected)
    params = {
        'response_type': 'code',
        'client_id': client[0],
        'redirect_uri': redirect_uri,
        'code_challenge': _challenge_of(verifier),
        'code_challenge_method': 'S256',
        'state': state,
        'resource': resource,
    }
    if scope:
        params['scope'] = scope
    endpoint = metadata['authorization_endpoint']
    url = endpoint + ('&' if '?' in endpoint else '?') + urllib.parse.urlencode(params)

    back = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(authorize(url)).query))
    # the issuer first (RFC 9207): an answer from another authorization server isn't acted on, error or not
    iss = back.get('iss')
    if iss is not None and iss != metadata['issuer']:
        raise ValueError(f"the login answered from '{iss}', not '{metadata['issuer']}'")
    if iss is None and metadata.get('authorization_response_iss_parameter_supported') is True:
        raise ValueError(f"the login's answer didn't say who sent it (iss), which {metadata['issuer']} promises to")
    if back.get('state') != state:
        raise ValueError("the login's answer isn't for this login (its state doesn't match)")
    if back.get('error'):
        raise ValueError(f"the login failed: {back['error']}" + (f" ({back['error_description']})" if back.get('error_description') else ''))
    if not back.get('code'):
        raise ValueError("the login's answer has no code")

    answer = _token_request(metadata['token_endpoint'], client[0], client[1], {
        'grant_type': 'authorization_code',
        'code': back['code'],
        'redirect_uri': redirect_uri,
        'code_verifier': verifier,
        'resource': resource,
    })
    tokens = _tokens_of(answer, resource, metadata['issuer'], metadata['token_endpoint'], client[0], client[1], None)
    doc.secret(secret, tokens['access_token'], [urllib.parse.urlsplit(server).netloc])
    return tokens


def refresh(doc, secret, tokens):
    if not tokens.get('refresh_token'):
        raise ValueError("there's no refresh token: log in again")
    answer = _token_request(tokens['token_endpoint'], tokens['client_id'], tokens.get('client_secret'), {
        'grant_type': 'refresh_token',
        'refresh_token': tokens['refresh_token'],
        'resource': tokens['resource'],
    })
    fresh = _tokens_of(answer, tokens['resource'], tokens['issuer'], tokens['token_endpoint'], tokens['client_id'], tokens.get('client_secret'), tokens['refresh_token'])
    doc.secret(secret, fresh['access_token'], [urllib.parse.urlsplit(tokens['resource']).netloc])
    return fresh


def _request(url, data=None, headers=None, method=None):
    """(status, headers, body bytes) of a request: an HTTP error status is an answer, not an exception."""
    request = urllib.request.Request(url, data=data, headers=headers or {}, method=method)
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return response.status, response.headers, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read()


def _json(body):
    try:
        value = json.loads(body)
        return value if isinstance(value, dict) else None
    except ValueError:
        return None


def _probe(server):
    """An MCP request without a token, for the server's challenge (a 401 with WWW-Authenticate), or None."""
    body = json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': 'server/discover', 'params': {}}).encode()
    status, headers, _ = _request(server, body, {
        'content-type': 'application/json',
        'accept': 'application/json, text/event-stream',
        'mcp-protocol-version': '2026-07-28',
        'mcp-method': 'server/discover',
    }, 'POST')
    if status not in (401, 403):
        return None
    return parse_challenge(headers.get('www-authenticate', ''))


def _get_json(url):
    try:
        status, _, body = _request(url, headers={'accept': 'application/json'})
    except (urllib.error.URLError, OSError, ValueError):
        return None
    return _json(body) if status == 200 else None


def _resource_metadata(server, from_challenge=None):
    url = urllib.parse.urlsplit(server)
    origin = f"{url.scheme}://{url.netloc}"
    tried = [from_challenge] if from_challenge else []
    if not from_challenge:
        if url.path not in ('', '/'):
            tried.append(f"{origin}/.well-known/oauth-protected-resource{url.path.rstrip('/')}")
        tried.append(f"{origin}/.well-known/oauth-protected-resource")
    for at in tried:
        found = _get_json(at)
        if found is not None:
            return found
    raise ValueError(f"no protected resource metadata for {server} (tried {', '.join(tried)})")


def _resource_of(server, metadata):
    canonical = canonical_resource(server)
    named = metadata.get('resource')
    if not isinstance(named, str):
        return canonical
    named = canonical_resource(named)
    if named != canonical and not canonical.startswith(named if named.endswith('/') else named + '/'):
        raise ValueError(f"the protected resource metadata is for '{metadata.get('resource')}', not {server}")
    return named


def _authorization_metadata(issuer):
    url = urllib.parse.urlsplit(issuer)
    origin = f"{url.scheme}://{url.netloc}"
    path = url.path.rstrip('/')
    if path:
        tried = [f"{origin}/.well-known/oauth-authorization-server{path}", f"{origin}/.well-known/openid-configuration{path}", f"{origin}{path}/.well-known/openid-configuration"]
    else:
        tried = [f"{origin}/.well-known/oauth-authorization-server", f"{origin}/.well-known/openid-configuration"]
    for at in tried:
        found = _get_json(at)
        if found is None:
            continue
        # a document for another issuer isn't used (RFC 8414 3.3)
        if found.get('issuer') != issuer:
            raise ValueError(f"the metadata at {at} is for '{found.get('issuer')}', not '{issuer}'")
        if not isinstance(found.get('authorization_endpoint'), str) or not isinstance(found.get('token_endpoint'), str):
            raise ValueError(f"the metadata at {at} has no authorization or token endpoint")
        return found
    raise ValueError(f"no authorization server metadata for {issuer} (tried {', '.join(tried)})")


def _client_for(metadata, redirect_uri, client_id, client_secret, client_name):
    if client_id and not client_id.startswith('https://'):
        return client_id, client_secret
    if client_id and metadata.get('client_id_metadata_document_supported') is True:
        return client_id, None
    endpoint = metadata.get('registration_endpoint')
    if isinstance(endpoint, str):
        host = urllib.parse.urlsplit(redirect_uri).hostname or ''
        body = json.dumps({
            'client_name': client_name,
            'redirect_uris': [redirect_uri],
            'grant_types': ['authorization_code', 'refresh_token'],
            'response_types': ['code'],
            'token_endpoint_auth_method': 'none',
            'application_type': 'native' if host in ('localhost', '127.0.0.1', '::1') else 'web',
        }).encode()
        status, _, answer = _request(endpoint, body, {'content-type': 'application/json', 'accept': 'application/json'}, 'POST')
        found = _json(answer) or {}
        if status >= 300 or not isinstance(found.get('client_id'), str):
            detail = f": {found['error']}" + (f", {found['error_description']}" if found.get('error_description') else '') if found.get('error') else ''
            raise ValueError(f"registering with {metadata['issuer']} failed ({status}{detail})")
        return found['client_id'], found.get('client_secret') if isinstance(found.get('client_secret'), str) else None
    if client_id:
        raise ValueError(f"{metadata['issuer']} doesn't take Client ID Metadata Documents or registration: give a client id registered with it")
    raise ValueError(f"{metadata['issuer']} doesn't take registration: give a client id registered with it (or a Client ID Metadata Document URL, if it takes them)")


def _token_request(endpoint, client_id, client_secret, fields):
    fields = dict(fields)
    headers = {'content-type': 'application/x-www-form-urlencoded', 'accept': 'application/json'}
    if client_secret:
        pair = f"{urllib.parse.quote(client_id, safe='')}:{urllib.parse.quote(client_secret, safe='')}"
        headers['authorization'] = 'Basic ' + base64.b64encode(pair.encode()).decode()
    else:
        fields['client_id'] = client_id
    status, _, body = _request(endpoint, urllib.parse.urlencode(fields).encode(), headers, 'POST')
    found = _json(body) or {}
    if status >= 300 or not isinstance(found.get('access_token'), str):
        detail = f": {found['error']}" + (f", {found['error_description']}" if found.get('error_description') else '') if found.get('error') else ''
        raise ValueError(f"the token request failed ({status}{detail})")
    return found


def _tokens_of(answer, resource, issuer, token_endpoint, client_id, client_secret, refresh_token):
    expires = answer.get('expires_in')
    return {
        'access_token': answer['access_token'],
        'token_type': answer.get('token_type', 'Bearer'),
        'refresh_token': answer['refresh_token'] if isinstance(answer.get('refresh_token'), str) else refresh_token,
        'expires_at': time.time() + expires if isinstance(expires, (int, float)) else None,
        'scope': answer.get('scope') if isinstance(answer.get('scope'), str) else None,
        'resource': resource,
        'issuer': issuer,
        'token_endpoint': token_endpoint,
        'client_id': client_id,
        'client_secret': client_secret,
    }


def _scopes_of(metadata):
    scopes = metadata.get('scopes_supported')
    return ' '.join(scopes) if isinstance(scopes, list) and scopes else None


def _random_text(length):
    """Random URL-safe text (for the PKCE verifier and the state)."""
    alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'
    return ''.join(secrets.choice(alphabet) for _ in range(length))


def _challenge_of(verifier):
    """The PKCE challenge for a verifier: base64url(SHA-256(verifier)), no padding."""
    return base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip('=')
