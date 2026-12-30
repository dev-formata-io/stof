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

"""Stof for Python (`pip install stof`): data that carries its own logic, run sandboxed in your process."""

from typing import Any, Callable, Dict, Iterable, List, Literal, Optional, Sequence, Union

Profile = Literal['prod', 'test', 'prod_docs', 'untrusted', 'docs']
Message = Union[str, bytes]

class Doc:
    """
    A Stof document. Safe to share across threads: a running call releases the GIL, so other Python threads go on,
    and it lets go of the document while it waits (Ex. on the network or a timer), so calls from other threads run
    meanwhile. Between waits a call has the document to itself.
    """

    def __init__(self) -> None:
        """Create a new document."""

    # Values

    def get(self, path: str, start: Optional[str] = None) -> Any:
        """Get a value by path (Ex. 'config.port'), with an optional starting object (an object ID)."""

    def set(self, path: str, value: Any, start: Optional[str] = None) -> bool:
        """Set a value by path, with an optional starting object (an object ID). False when it can't be set."""

    def clone(self) -> 'Doc':
        """
        A copy of this document that's its own: the same objects and data (a change to one never shows in the other),
        sealed the same, with the same limits, network access, keys, library functions, and AI providers. Library
        functions are shared, not copied: one that refers to this document still does. `copy.copy(doc)` and
        `copy.deepcopy(doc)` give the same copy.
        """

    def __copy__(self) -> 'Doc': ...
    def __deepcopy__(self, memo: Any) -> 'Doc': ...

    def remove(self, path: str, shallow: bool = False) -> bool:
        """
        Remove a field, function, or object by path (Ex. 'config.staging'), like drop() in Stof. A field that holds
        an object drops the object too, unless shallow. Returns whether anything was removed.
        """

    # Running

    def iterate(self, path: str, args: Any = None, close: Optional[str] = None, timeout: Optional[float] = None) -> "DocIter":
        """
        Call a function again and again, giving each value it returns as it comes, until it returns None: a call's
        output as it arrives (Ex. `ai.forward_next`, server-sent event text to write as it is). Stopping early
        (`close()`, leaving a `with` block, or dropping the iterator) calls `close` with the same arguments, when given
        (Ex. 'ai.forward_close'). A `timeout` (seconds, math.inf for none) is each call's time limit in place of
        set_max_execution_time's (Ex. for a model that pauses to think).
        Ex. `for chunk in doc.iterate('ai.forward_next', [call], close='ai.forward_close'): write(chunk)`
        """
        ...

    def call(self, path: str, args: Any = None, id: Optional[str] = None, timeout: Optional[float] = None) -> Any:
        """
        Call a function in the document by path. Arguments are a list (Ex. `doc.call('total', [21])`), a single
        value, or None for no arguments. Raises ValueError with the error when the call fails. Give it an `id` to be
        able to stop it from another thread with `exit(id)` (it returns None then). A `timeout` (seconds, math.inf for
        none) is this call's time limit in place of the document's (set_max_execution_time), Ex. for an agent's loop.
        """

    def exit(self, id: str) -> bool:
        """
        Stop a running call by the id it was given (`call(.., id=...)`), from any thread: its processes end at their
        next step, the streams it opened close, and the call returns None. Returns whether that call was running.
        """

    def call_source(self, src: str, args: Any = None, node: Optional[str] = None, id: Optional[str] = None, timeout: Optional[float] = None) -> Any:
        """
        Call a function from Stof source without adding it to the document (Ex. a one-off script or check). The
        source's first function runs as if it were defined on node (an object path or ID, the root by default), and
        everything the source declares is removed after the call. `id` and `timeout` are as in `call`.
        """

    def load(self, node: Optional[str] = None) -> int:
        """
        Run the document's #[load] functions (in node and the objects in it, an object path or ID, or the whole
        document), which bring in its dependencies (Ex. with import), and wait for them. Returns how many ran. Call it
        after parsing; it's safe to call again (imports already there aren't fetched). Imports use the document's
        Http.fetch, so allow the hosts they need first (allow_http_hosts).
        """

    def run(self, attributes: Union[str, Sequence[str], None] = None) -> str:
        """Run the functions with the given attribute(s) (#[main] when None)."""

    def lib(self, lib: str, name: str, func: Callable[..., Any], is_async: bool = False) -> None:
        """
        Add a Python function as a library function: `doc.lib('App', 'total', fn)` is `App.total(..)` (or
        `App::total(..)`) in Stof. It belongs to this document, and runs with the GIL on the thread making the call.
        It can call other documents, but not the one that called it (that raises), unless it's async
        (`is_async=True`, awaited in Stof: `await App.total(..)`). An async function runs while its call waits for
        it, with the document let go, so it can call back into the document (get, set, call), and other threads'
        calls run meanwhile.
        """

    def ai(self) -> None:
        """
        Give this document the AI package (@formata/ai: the Ai type, McpServer, and the adapters; see its README), so
        its code can use them: as the root object AiPackage now, and with `import '@formata/ai'` in what you parse
        after (a document has it once). It's built into this module: nothing to install or fetch. Call it before
        parsing code that uses its types.
        """

    def ai_provider(self, name: str, provider: Callable[[Dict[str, Any]], Iterable[Dict[str, Any]]]) -> None:
        """
        Add a model provider that runs in Python, for the @formata/ai package: a provider with `'adapter': 'host'`
        (and `'host': name`, or the same name) calls it. `provider` takes the call (a dict: `provider`, `model`,
        `stream`, and `request`, the request as the hooks left it) and gives its events in the common format: a list,
        or any iterable (Ex. a generator yielding them as they arrive). An exception is an error of the kind 'server';
        give an error event (`{'type': 'error', 'error': {'kind': .., 'message': .., 'retry': ..}}`) to say more.
        """

    def mcp_login(self, server: str, secret: str, redirect_uri: str, authorize: Callable[[str], str], challenge: Optional[Dict[str, Any]] = None, client_id: Optional[str] = None, client_secret: Optional[str] = None, client_name: str = 'Stof', scope: Optional[str] = None) -> Dict[str, Any]:
        """
        Log in to an MCP server with OAuth (for the @formata/ai package's McpServer), and give this document the access
        token as the key `secret` for that server's host. You open the browser: `authorize(url)` shows the login page
        and returns the URL the browser was sent back to (Ex. from a local server at `redirect_uri`). It finds the
        server's authorization server, gets a client id (`client_id` as given, a Client ID Metadata Document URL, or
        registration), logs in with PKCE, checks the answer, and gets the tokens: a dict (`access_token`,
        `refresh_token`, `expires_at`, `scope`, and what refreshing needs) to keep (it's secret) and refresh with
        mcp_refresh. Pass an McpServer auth error's `challenge` if you have one.
        """

    def mcp_refresh(self, secret: str, tokens: Dict[str, Any]) -> Dict[str, Any]:
        """Get a new access token with the refresh token in `tokens` (mcp_login's), as the key `secret`."""

    # Access (everything is off by default)

    def allow_system(self) -> None:
        """Give this document file system and environment access: the fs library, env functions, and file imports."""

    def allow_http(self) -> None:
        """Give this document network access (the Http library), to any public host."""

    def allow_private_network(self) -> None:
        """Let a document allowed any host (allow_http) reach this machine and private networks too."""

    def allow_http_hosts(self, hosts: List[str]) -> None:
        """
        Give this document network access to these hosts only: requests (and redirects) to any other host fail. An
        entry is a host name (any port, Ex. 'api.example.com') or a host and port ('localhost:8080').
        """

    def secret(self, name: str, key: str, hosts: List[str]) -> None:
        """
        Give this document a key for HTTP requests (Ex. an API key) that its code can use but not read:
        `Http::secret(name)` in Stof gives a placeholder, and the key goes in its place in a request's headers (or
        bearer), only for these hosts. A request carrying it anywhere else fails.
        Ex. `doc.secret('anthropic', os.environ['ANTHROPIC_API_KEY'], ['api.anthropic.com'])`
        """

    def remove_secret(self, name: str) -> bool:
        """Remove a key given with secret. Returns whether there was one."""

    def keyring(self, keyring: str, unlock: List[str]) -> List[str]:
        """
        Open a keyring (Doc.seal_keyring, or Keyring::seal in Stof) with any one of these unlock keys, and give this
        document its keys as secret() does: code uses them with `Http::secret(name)`, for their own hosts only, and
        never sees them. Returns the keys' names. Raises ValueError when none of the unlock keys opens it.
        Ex. `doc.keyring(os.environ['STOF_KEYRING'], unlock_keys)`
        """

    def disallow_http_hosts(self, hosts: List[str]) -> bool:
        """
        Stop allowing these hosts (listed with allow_http_hosts). Removing every listed host leaves none allowed.
        Returns False when any host is allowed (allow_http without a list).
        """

    def allow_html_tags(self, tags: List[str]) -> None:
        """Elements the html format may write: only these, instead of the standard and custom elements."""

    def allow_html_attributes(self, attributes: List[str]) -> None:
        """Attributes the html format writes only when allowed: style, action, and formaction."""

    def keep_source(self, keep: bool = True) -> None:
        """Keep each function's source text from now on, so the readable `stof` export writes functions as Stof."""

    def quiet(self, quiet: bool = True) -> None:
        """Print nothing to the console: no parse warnings, test progress, or pln/err/dbg output."""

    def set_max_execution_time(self, seconds: Optional[float]) -> None:
        """How long a call can run, in seconds, before it fails (None for no limit). Defaults to 120."""

    def set_max_memory(self, bytes: Optional[int]) -> None:
        """How much memory a call can use, in bytes, before it fails (None for no limit). Defaults to 256 MB."""

    # Import and export

    def parse(self, stof: str, node: Optional[str] = None, profile: Profile = 'prod') -> bool:
        """
        Parse some Stof into this document (into node, an object path or ID, or the root). Profile 'untrusted' is for
        source from somewhere else: declarations only (nothing runs while it's parsed, no imports, no #[type]s);
        parse it into a fresh object, then seal that object confined before calling it.
        """

    def string_import(self, src: str, format: str = 'stof', node: Optional[str] = None, profile: Profile = 'prod') -> bool:
        """Import text in a format (Ex. 'stof', 'json', 'yaml', 'toml') into node, or the root."""

    def binary_import(self, bytes: bytes, format: str = 'bstf', node: Optional[str] = None, profile: Profile = 'prod') -> bool:
        """Import bytes in a format (Ex. 'bstf') into node, or the root."""

    def string_export(self, format: str = 'json', node: Optional[str] = None) -> str:
        """Export node (an object path or ID, the root by default) as text in a format (Ex. 'json', 'stof')."""

    def binary_export(self, format: str = 'bstf', node: Optional[str] = None) -> bytes:
        """Export node (an object path or ID, the root by default) as bytes in a format (Ex. 'bstf')."""

    # Sealing

    def seal(self, path: str, fields: bool = False, digest: Optional[str] = None, public_key: Optional[str] = None,
             signature: Optional[str] = None, removable: bool = False, reads: Optional[List[str]] = None,
             hosts: Optional[List[str]] = None, libs: Optional[List[str]] = None, time: Optional[float] = None,
             calls: Optional[List[str]] = None, writes: Optional[List[str]] = None, memory: Optional[float] = None) -> str:
        """
        Seal an object (path, or a type as '<Name>') and everything under it: its functions can be called but not
        changed. With fields, its fields are frozen too. With digest, only if its digest is that; with public_key and
        signature, only if the digest is signed by that key (`Doc.sign(secret, 'stof/seal', digest)`). With
        removable, it can still be removed whole. With reads, its code reaches only itself and those objects; with
        hosts, its Http.fetch reaches only those hosts; with libs, it calls only those libraries; with time (ms), it
        runs for at most that long each time it's entered; with calls (function paths), those functions are its
        gates; with writes (paths), it may change those objects too; with memory (bytes), what it keeps from one call
        to the next, with what its code uses while it runs, stays under that (set_max_memory's limit starts over with
        each call). Returns the digest.
        """

    def unseal(self, path: str) -> None:
        """Unseal an object that seal sealed (path, or a type as '<Name>')."""

    def digest(self, path: str, fields: bool = False) -> str:
        """The seal digest of an object (path, or a type as '<Name>'), with its fields' values when fields."""

    def sealed(self, path: str) -> Optional[Dict[str, Any]]:
        """How an object is sealed: a dict with part, fields, removable, and confined, or None when it isn't."""

    # Keys and text tools

    @staticmethod
    def unlock_key() -> str:
        """A new unlock key for keyrings (AGE-SECRET-KEY-PQ-1..., an age post-quantum identity). Keep it apart from the keyring."""

    @staticmethod
    def unlock_public(unlock: str) -> str:
        """The public half (age1pq1...) of an unlock key: what a keyring is sealed to. It can't open anything."""

    @staticmethod
    def seal_keyring(recipients: List[str], keys: Dict[str, Dict[str, Any]]) -> str:
        """
        Seal keys into a keyring (one line of text) that any one of these unlock keys opens: `recipients` are their
        public halves (Doc.unlock_public), and `keys` has each key by name with the hosts it may go to.
        Ex. `Doc.seal_keyring([public], {'openai': {'key': os.environ['OPENAI_API_KEY'], 'hosts': ['api.openai.com']}})`
        """

    @staticmethod
    def generate_key() -> str:
        """A new secret key (base64, 32 bytes from the system's secure random source). Share only its public key."""

    @staticmethod
    def public_key(secret_key: str) -> str:
        """The public key (base64) for a secret key."""

    @staticmethod
    def sign(secret_key: str, context: str, message: Message) -> str:
        """
        Sign a message (str as UTF-8, or bytes) under a context (Ex. 'orders/v1') with a secret key: the signature
        (base64). It verifies only under the same context (in documents: Key.verify(public, context, message, sig)).
        """

    @staticmethod
    def verify(public_key: str, context: str, message: Message, signature: str) -> bool:
        """Is this a signature over this message (str or bytes), under this context, by this public key?"""

    @staticmethod
    def outline(text: str) -> List[Dict[str, Any]]:
        """
        The fields and functions in a Stof text: dicts with kind ('field' or 'fn'), path, name, object, line, col, and
        value (its source).
        """

    @staticmethod
    def edit(text: str, edits: List[Dict[str, Any]]) -> str:
        """
        Edit a Stof text in place: edits like {'set': 'a.b', 'value': 1}, {'set': 'a.b', 'stof': '1GB'},
        {'set_fn': 'a.f', 'stof': 'fn f() {}'}, {'remove': 'a.b'}, or {'rename': 'a.b', 'to': 'c'}.
        """


class StofError(ValueError):
    """
    A Stof call that failed (Doc.call, Doc.call_source): its message says why, as these failures did before (it's a
    ValueError, as they were). `value` is what the document threw, when the call failed because something threw (Ex.
    `throw({'kind': 'denied', 'message': 'out of budget'})` gives that dict), else None.
    """
    value: Any


class DocIter:
    """What `Doc.iterate` gives: an iterator over a function's results until it returns None (also a context manager)."""
    def __iter__(self) -> "DocIter": ...
    def __next__(self) -> Any: ...
    def close(self) -> None:
        """Stop early, calling the close function (once). Nothing to do once the results ended."""
        ...
    def __enter__(self) -> "DocIter": ...
    def __exit__(self, *exc: Any) -> bool: ...
