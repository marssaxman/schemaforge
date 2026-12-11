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


## Design

The [v1 grammar](docs/GRAMMAR.md) and [language specification](docs/LANGUAGE_SPEC.md)
describe the language and its behavior.

Use `.schemaforge` for schema source files, as in
[`people.schemaforge`](examples/people.schemaforge).

In your schema file, declare the tables and their fields, along with the
queries and procs your application will call. Run the CLI's `build` command
on the file, then add the generated crate to your project's `Cargo.toml` as
a path dependency using the directory the command prints.

In your Rust code, import `Db` from the generated crate and call `Db::new()`
to create an empty in-memory store. Call your queries and procs as methods
on that instance. In the People example, `db.insert_person(...)` adds a row
and `db.list_names_and_ids()` returns the names and IDs.

## Examples

See how Schemaforge models data and operations from existing projects.
The [Cataclysm schema](examples/cataclysm.schemaforge) limits each square
to one occupant and swaps two occupants in a single proc. The
[codespan schema](examples/codespan.schemaforge) uses an ordered query to
find the source line for a byte offset. The
[case studies](docs/case-studies/README.md) explain the workloads behind
these and eight other schemas.

## Quickstart

Build the People example into a Rust library under `target/schemaforge-out`.

```bash
cargo run -p schemaforge-cli -- build examples/people.schemaforge
```

List the compiler passes.

```bash
cargo run -p schemaforge-cli -- list-passes
```

Resolve a serialized v1 AST into schema IR. Use `-` for stdin or stdout.

```bash
cargo run -p schemaforge-cli -- run-pass resolve-schema \
  --in schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.ast.kdl --out -
```

## Tests

```bash
cargo test
```

The [independent grammar checks](schemaforge/testdata/parser/README.md#independent-grammar-check)
run with Python 3.
