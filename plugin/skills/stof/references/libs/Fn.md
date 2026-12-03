# Function Library (Fn)
Library for working with and calling functions, linked to the 'fn' type.

## Example Usage
```rust
#[main]
fn main() {
    const f = ():str => 'hello';
    assert_eq(Fn::call(f), 'hello');
    assert_eq(f.call(), 'hello');
    assert_eq(f(), 'hello');
}
```

# Fn::attributes(func: fn) -> map
Get a map of attributes (name & value) that this function has, if any.
```rust
const func: fn = self.hi; // #[hi] fn hi() {}
assert_eq(func.attributes(), {"hi": null});
```

# Fn::bind(func: fn, to: obj) -> bool
Bind a function to an object. This will remove the object from the nodes that currently reference it and place it on the "to" object.
```rust
const func = ():str => self.msg ?? 'dne';

const to = new { msg: 'hi' };
func.bind(to);

assert_eq(func(), 'hi');
```

# Fn::call(func: fn, ..) -> unknown
Call this function, using any arguments given after the function itself (some library functions can take N arguments, this is one of them).
```rust
const func: fn = (name: str):str => "Hi, " + name;
assert_eq(func.call("Bob"), "Hi, Bob");
```

# Fn::call_expanded(func: fn, ..) -> unknown
Call this function, using any arguments given after the function itself. However, if an argument is a collection (ex. list), expand the list values out as arguments themselves.
```rust
const func: fn = (name: str):str => "Hi, " + name;
assert_eq(func.call_expanded(["Bob"]), "Hi, Bob");
```

# Fn::call_expanded_on(func: fn, on: obj, ..) -> unknown
`Fn::call_on`, with collection arguments (Ex. a list) expanded into arguments, like `Fn::call_expanded`.
```rust
const ada = new Greeter { name: 'Ada' };
assert_eq(ada.prototype().greet.call_expanded_on(ada, []), 'Hi, Ada');
```

# Fn::call_on(func: fn, on: obj, ..) -> unknown
Call this function with `self` as `on`, using any arguments given after the object. `on` must have the function: its own, or one from its type (its prototype, or theirs), the same as `on.name(..)` would call. That's how code that collects functions from objects (Ex. hooks or tools) calls a type's functions for each instance.
```rust
#[type]
Greeter: {
    str name: 'none'
    fn greet() -> str { `Hi, ${self.name}` }
}
fn check() {
    const ada = new Greeter { name: 'Ada' };
    const greet = ada.prototype().greet;
    assert_eq(greet.call_on(ada), 'Hi, Ada');
}
```

# Fn::data(func: fn) -> data
Get the data pointer for this function.
```rust
const func: fn = self.hi;
assert(func.data().exists());
```

# Fn::has_attribute(func: fn, name: str) -> bool
Returns true if the given function has an attribute with the given name.
```rust
const func: fn = self.hi; // #[hi] fn hi() {}
assert(func.has_attribute("hi"));
```

# Fn::id(func: fn) -> str
Get the data ID for this function (shorthand for "func.data().id()").
```rust
const func: fn = self.hi;
assert_eq(func.id(), func.data().id());
```

# Fn::is_async(func: fn) -> bool
Is this function async? This is just shorthand for checking if an "async" attribute exists (what makes a func async).
```rust
const func: fn = self.hi; // async fn hi() {}
assert(func.is_async());
```

# Fn::name(func: fn) -> str
Get the name of this function.
```rust
const func: fn = self.hi; // fn hi() {}
assert_eq(func.name(), "hi");
```

# Fn::obj(func: fn) -> obj
Get the first object found that references this function.
```rust
const func: fn = self.hi;
assert_eq(func.obj(), self);
```

# Fn::objs(func: fn) -> list
Get a list of all objects that this function is attached to.
```rust
const func: fn = self.hi;
assert_eq(func.objs(), [self]);
```

# Fn::params(func: fn, detailed: bool = false) -> list
Get a list of expected parameters for this function (tuple containing the name and type). With `detailed`, each is a map instead: `name`, `type`, and `default` (whether the parameter has a default value, so a call can leave it out), Ex. to describe a function as a tool.
```rust
const func: fn = self.hi; // fn hi(a: int, b: str = 'x') {}
assert_eq(func.params(), [("a", "int"), ("b", "str")]);
assert_eq(func.params(true), [{'name': 'a', 'type': 'int', 'default': false}, {'name': 'b', 'type': 'str', 'default': true}]);
```

# Fn::remove_attribute(func: fn, name: str) -> bool
Remove an attribute from this function. Returns true if it had the attribute. A sealed function's attributes can't change: that's an error.
```rust
const func: fn = self.notify; // #[on_order] fn notify() {}
assert(func.remove_attribute('on_order'));
```

# Fn::return_type(func: fn) -> str
Get the return type for the given function.
```rust
const func: fn = self.hi; // fn hi() -> int { 42 }
assert_eq(func.return_type(), "int");
```

# Fn::set_attribute(func: fn, name: str, value: unknown = null) -> bool
Set an attribute on this function (adding it, or replacing its value). A null value is an attribute with no value, like `#[main]`. Attributes are behavior (what runs by attribute, how a value is exported), so a sealed function's attributes can't change: that's an error.
```rust
const func: fn = self.notify;
func.set_attribute('on_order');
assert(func.has_attribute('on_order'));
```

