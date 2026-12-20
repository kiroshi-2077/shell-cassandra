<!-- Modified for Shell Cassandra from milo-guards. See NOTICE. -->

# shell-cassandra-code

[Shell Cassandra](../../README.md) uses this crate to inspect inline Python,
JavaScript, Ruby and Perl without running an interpreter. Ruby and Perl
are optional features enabled by default.

Use `read` to collect actions and `understand` to check whether the reader
recognizes the whole snippet. An empty list of actions can still accompany
`NotUnderstood`. Input above 64 KiB exceeds the reader's length limit.

## Use from a sibling checkout named `shell-cassandra`

```toml
[dependencies]
shell-cassandra-code = { path = "../shell-cassandra/crates/code" }
```

## Example

```rust
use shell_cassandra_code::{read, understand, Act, Arg, Language, Understanding};

// A snippet that computes is understood, and does nothing to a file.
let code = "print(1 + 1)";
assert!(read(Language::Python, code).acts.is_empty());
assert_eq!(
    understand(Language::Python, code),
    Understanding::Understood { imports: true },
);

// A delete is an act with the path it names, kept whatever the code is.
let code = "import shutil\nshutil.rmtree('/home/me')";
let reading = read(Language::Python, code);
assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Known(path))] if path == "/home/me"));
assert_eq!(understand(Language::Python, code), Understanding::NotUnderstood);

// A name only known when the code runs is an argument it does not know.
let reading = read(Language::JavaScript, "require('fs').rmSync(process.argv[1])");
assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Unknown(_))]));
```

Each function parses the code it is given. A caller that asks more than one
question of a piece of code, or reads several pieces of one line, asks them
through one `Budget` made for the whole: the code is parsed once for all its
questions, and all the readings share one bound on the work, so reading the
code inside code, or many pieces, does not multiply it.

```rust
use shell_cassandra_code::{Budget, Language, Understanding};

let code = "import shutil\nshutil.rmtree('/home/me')";
let budget = Budget::new(code.len());
let reading = budget.read(Language::Python, code);
// Answered from the same parse.
assert_eq!(budget.understand(Language::Python, code), Understanding::NotUnderstood);
assert!(budget.parses(Language::Python, code));
assert_eq!(reading.acts.len(), 1);
assert!(!budget.is_spent());
```

Code with a syntax error is not read through it: `read` gives an
`Act::Unread` alone. Code the reader stops on, past the work its budget
allows (counted, never timed), is not read either, and the budget is then
spent: every later question within it gets the cautious answer.

## License

Shell Cassandra's original contributions are licensed under
[MITNC-1.0](../../LICENSE). See [NOTICE](../../NOTICE) for upstream terms.
