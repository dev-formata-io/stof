# Keyring Library (Keyring)
One secret for many keys: a keyring is the keys for HTTP requests (`Http::secret`), each with the hosts it may go to, sealed into one line of text (`stof-keyring-1:...`). Any one of the unlock keys it was sealed to opens it. Keep the keyring and the unlock keys in different places (Ex. the keyring in a server's environment, the unlock keys in a policy a service sends it): neither gives a key alone, and removing an unlock key from where it's kept stops the keyring opening with it.

Make unlock keys (`Keyring::generate`) and share their public halves (`Keyring::public`). Seal keys to those (`Keyring::seal`) where the keys already are, so they never pass through the service that keeps the unlock keys. Open a keyring (`Keyring::open`) to give the document its keys: code uses them with `Keyring::secret(name)` (the same as `Http::secret(name)`) and never sees them. Hosts open keyrings too (`Graph::http_keyring`, `StofDoc.keyring`, `Doc.keyring`), as the host's own keys.

Unlock keys are age post-quantum identities (hybrid ML-KEM-768 and X25519). A keyring is about 2KB bigger for each unlock key it's sealed to (about 4.5KB for two). Adding an unlock key means sealing the keyring again, so seal to a spare. Opening a keyring reads it as data only: it never runs code. Requires the "age_encrypt" feature (the JavaScript SDK and the Python package have it).

## Example Usage
```rust
#[main]
fn main() {
    const unlock = Keyring::generate();             // kept apart from the keyring
    const spare = Keyring::generate();              // for when the first is replaced
    const keyring = Keyring::seal([Keyring::public(unlock), Keyring::public(spare)], {
        'openai': { 'key': 'sk-openai', 'hosts': ['api.openai.com'] },
    });

    pln(Keyring::open(keyring, [unlock]));          // ['openai']
    const placeholder = Keyring::secret('openai');  // the key goes in its place, for api.openai.com only
}
```

# Keyring::generate() -> str
A new unlock key (`AGE-SECRET-KEY-PQ-1...`, an age post-quantum identity: hybrid ML-KEM-768 and X25519). Keep it where the keyring isn't (Ex. a policy a service sends the server), and seal keyrings to its public half (`Keyring::public`).
```rust
const unlock = Keyring::generate();
const public = Keyring::public(unlock); // age1pq1...
```


# Keyring::open(keyring: str, unlock: str | list) -> list
Open a keyring with any one of the unlock keys, and give the document its keys for HTTP requests (as `Http::secret(name, key, hosts)` does): code uses them with `Keyring::secret(name)` (or `Http::secret(name)`), for their own hosts only. Returns the keys' names; the keys themselves are never values. A key the host gave with the same name wins. An error when none of the unlock keys opens it (Ex. the one it was sealed to was removed). A confined sealed part can't open keyrings.
```rust
Keyring::open(env('STOF_KEYRING'), self.unlock_keys); // ['anthropic', 'openai']
const resp = await Http::fetch('https://api.openai.com/v1/models', bearer = Keyring::secret('openai'));
```


# Keyring::public(unlock: str) -> str
The public half (`age1pq1...`) of an unlock key: what `Keyring::seal` seals to. It can't open anything, so it can be shared (Ex. with whoever seals the keyring).


# Keyring::seal(recipients: str | list, keys: obj | map) -> str
Seal keys into a keyring that any one of the unlock keys opens: `recipients` are their public halves (`age1pq1...`, from `Keyring::public`), and `keys` has each key by its name, with the hosts it may go to (a map, `{ 'openai': { 'key': 'sk-...', 'hosts': ['api.openai.com'] } }`, or an object). The keyring is one line of text (`stof-keyring-1:...`), so it fits in an environment variable. Its hosts are sealed in: a key can't be sent anywhere else without sealing it again. Adding an unlock key later means sealing again, so seal to a spare.

Seal where the keys already are (Ex. on your own machine), so they never pass through anywhere else: only the public halves need to come from whoever keeps the unlock keys.
```rust
const unlock = Keyring::generate();
const keyring = Keyring::seal([Keyring::public(unlock)], {
    'openai': { 'key': env('OPENAI_API_KEY'), 'hosts': ['api.openai.com'] },
    'anthropic': { 'key': env('ANTHROPIC_API_KEY'), 'hosts': ['api.anthropic.com'] },
});
```


# Keyring::secret(name: str) -> str
The placeholder for a key a keyring gave (the same as `Http::secret(name)`), to use in a request's headers or `bearer`. When the request is sent, the key goes in its place, for its own hosts only.
```rust
Keyring::open(env('STOF_KEYRING'), self.unlock_keys);
const resp = await Http::fetch('https://api.openai.com/v1/models', bearer = Keyring::secret('openai'));
```


