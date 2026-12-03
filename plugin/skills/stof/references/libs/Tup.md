# Tuple Library (Tup)
Library linked with the tuple type.

## Example Usage
```rust
#[main]
fn main() {
    const a = (1, 2);
    assert_eq(a[0], 1);
    assert_eq(a.at(1), 2);
    assert_eq(Tup::at(a, 1), 2);
}
```

# Tup::at(tup: (..), index: int) -> unknown
Return the value (optionally by reference) at the given index in the tuple.
```rust
const tup = ("hi", 42, true);
assert_eq(&tup[1], 42);
```


# Tup::get(tup: (unknown, unknown), index: int) -> unknown
The value at an index (`tup[i]` calls this), optionally by reference: the same as `at`, which a `for` loop calls.
```rust
const tup = (1, 'two');
assert_eq(tup[1], 'two'); // Tup::get(tup, 1)
```

# Tup::len(tup: (..)) -> int
Return the length of this tuple.
```rust
const tup = ("hi", 42, true);
assert_eq(tup.len(), 3);
```


# Tup::set(tup: (..), index: int, value: unknown) -> void
Set the item at an index (`tup[i] = value` calls this), as `List.set` does for a list: the value is assigned (a list
given here is a copy), and an index that isn't in the tuple is an error. A tuple's length never changes.
```rust
const tup = ('beta', 1);
tup[1] = 2; // Tup::set(tup, 1, 2)
assert_eq(tup, ('beta', 2));
```

