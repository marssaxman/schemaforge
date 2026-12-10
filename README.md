# Schemaforge
This is a domain-specific language for lightweight database schemas.
Schemaforge compiles a schema into a bespoke, in-memory database engine,
emitting source code you can include into your project.

This project is in early development.


## What is this for?

Schemaforge is not a conventional database engine, but a declarative,
automated alternative to managing data with structs and containers. It is
meant to be lightweight enough that you might write a schema for a single
module, or a single operation, letting schemaforge manage memory, indexing,
query optimization, and constraint enforcement details while you focus on the
process you actually care about.

Persistence, network access, migration, and ad-hoc queries are all out of
scope for this tool.


## Language design

The [v1 grammar](docs/GRAMMAR.md) and [language specification](docs/LANGUAGE_SPEC.md)
describe the draft language. The current compiler is an earlier prototype.

Use `.schemaforge` for schema source files, as in
[`people.schemaforge`](examples/people.schemaforge). The CLI also accepts
`.sf` as shorthand.

## Design examples

The [case studies](docs/case-studies/README.md) trace ten small in-memory
stores in C++ and Rust projects. Each includes a schema sketch, caller-visible
behavior, and a question for the language design.

## Quickstart

List passes:

```bash
cargo run -p schemaforge-cli -- list-passes
```

Run a pass (use `-` for stdin/stdout):

```bash
cargo run -p schemaforge-cli -- run-pass resolve --in fixtures/input.kdl --out -
```

## Tests

```bash
cargo test
```

The [independent grammar checks](schemaforge/testdata/parser/README.md#independent-grammar-check)
run with Python 3.
