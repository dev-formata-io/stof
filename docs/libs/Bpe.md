# Bpe

# Bpe::blob(bpe: Data<Bpe>) -> blob
The vocabulary file this was loaded from (tiktoken format), Ex. to store it or hand it to another document: `Bpe::from_blob(Bpe::blob(vocab), vocab.pattern())` loads the same vocabulary.


# Bpe::count(bpe: Data<Bpe>, text: str | list) -> int
How many tokens `text` is with this vocabulary (a list counts each string in it and sums them). Special tokens (Ex. `<|endoftext|>`) count as ordinary text, the way a provider counts what a user sends. Faster than `encode(..).len()`: no list is made.
```rust
assert_eq(vocab.count(['hello', ' world']), 2);
```


# Bpe::decode(bpe: Data<Bpe>, tokens: list) -> str
The text for a list of token ids (bytes that aren't valid UTF-8 on their own, Ex. half a character, become U+FFFD). Throws on an id the vocabulary doesn't have.


# Bpe::encode(bpe: Data<Bpe>, text: str) -> list
The token ids (ranks) for `text`. Throws if a piece has bytes the vocabulary can't spell (vocabularies with every single byte, like OpenAI's, always can).


# Bpe::estimate(text: str | list, pattern?: str) -> int
An estimate of the tokens in `text` with no vocabulary at all: it splits the text the way a real count does (`pattern`, the `o200k_base` pattern by default), then estimates each piece from its length and kind. Tuned against `o200k_base`, it is within a few percent on code and prose (characters / 4 is off by about 10%). Use it when there's no vocabulary for a model (Ex. Claude's isn't public), and `count` when there is.
```rust
assert_eq(Bpe::estimate('hello world'), 2);
```


# Bpe::from_blob(vocab: blob, pattern?: str, context: obj = self) -> Data<Bpe>
Load a byte pair encoding vocabulary, kept on `context` as `Data<Bpe>`. `vocab` is a tiktoken file: one token per line, its bytes in base64 and its rank (Ex. `IQ== 0`). `pattern` splits text into pieces before merging (Rust regex syntax, plus the `\s+(?!\S)` whitespace rule OpenAI's patterns end with); it defaults to the `o200k_base` pattern. Stof ships no vocabularies: load the file your model needs (Ex. from the Limitr repo, or the host).

The ranks are built when the vocabulary loads and held in memory, packed (Ex. `o200k_base`, 200k tokens, is about 6 MB, plus the 3.6 MB file it keeps for `blob`), and freed when the last copy of this data is dropped: `drop(vocab)`, or drop the object it lives on. Load a vocabulary once and reuse it; copies share the tables. An export of the object (Ex. BSTF) carries the vocabulary file.
```rust
const vocab = Bpe::from_blob(fs.read('o200k_base.tiktoken'));
assert_eq(vocab.count('hello world'), 2);
```


# Bpe::pattern(bpe: Data<Bpe>) -> str
The split pattern this vocabulary uses.


