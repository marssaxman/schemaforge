# Would Schemaforge be useful in Python?

This is a design exploration. Python support is undecided. The
[v1 language specification](LANGUAGE_SPEC.md) defines the behavior any
implementation would have to preserve.

Python makes the first dictionary cheap to write. The case for Schemaforge
gets stronger when a single operation must keep several dictionaries, sets
and lists consistent, even if it fails halfway through. A second reason to
use it would be to move a whole operation into native code without asking a
Python developer to write an extension by hand.

## Where to try it

Start with two workloads that put pressure on different parts of the design.

- **[Cataclysm](case-studies/cataclysm.md)** keeps a roster and indexes
  occupancy in both directions. A swap can exchange two occupied squares
  because uniqueness applies to the completed edit. Adding a creature to an
  occupied square must undo the earlier roster insertion. Check both lookup
  directions and the position assigned by the next successful insertion.
- **[VFS](case-studies/vfs.md)** could model a Python build tool or language
  server. A path keeps its identity through deletion and recreation. Pending
  changes keep their first ticket and latest payload. Try writing A, then B,
  then replacing A. The drain must return A before B. A literal translation of
  the schema's delete and reinsert into a [Python dictionary](https://docs.python.org/3/library/stdtypes.html#mapping-types-dict)
  would move A to the end. Also force a failure after taking a batch and
  check that the next drain returns the original order and payloads.

Use [codespan](case-studies/codespan.md) as a counterexample. A Python
programmer who only needs line lookup can solve it with a sorted list and
`bisect_right`. The cost of adding a schema and a build step matters,
especially for a store used by a single operation.

## Two ways to deliver the same API

| Candidate | What to try | Cost to investigate |
| --- | --- | --- |
| Generated Python | Emit an annotated, inspectable module using the standard library. Let applications check it in and regenerate only on schema changes. | Interpreter work per row, object overhead, checked arithmetic and rollback |
| Generated Rust with [PyO3](https://pyo3.rs/) bindings | Generate an extension and type stubs. Keep indexes and entire procs in Rust, passing opaque Python objects through as handles. | Building and distributing wheels, argument validation, result conversion, interpreter access and object lifetime |

The native option can reuse the Rust engine. Its best case is a small
number of calls doing substantial work inside the store. Measure the other
extreme too, including a single lookup and a drain that materializes many
Python objects. If a SQLite target becomes available, Python's `sqlite3`
module offers another comparison for workloads that target supports.

## Binding decisions to test

- **Validate at entry.** Generate annotations for editors and type checkers.
  [Annotations and `NewType`](https://docs.python.org/3/library/typing.html#newtype)
  alone cannot enforce [host argument rules](LANGUAGE_SPEC.md#host-arguments).
  Check nested inputs even if unused. Distinguish never-issued references,
  wrong-store references and stale references from the same store. Preserve
  the whole-row origin exemption when validating row data.
- **Check arithmetic.** Python's [numeric types](https://docs.python.org/3/library/stdtypes.html#numeric-types-int-float-complex)
  accept `bool` as an integer, grow integers beyond fixed widths and round
  `//` down. Test rejection of `True` for a plain integer, overflow of
  `u8` at 255 + 1, and division of −7 by 3 (quotient −2, remainder −1).
- **Preserve distinctions.** Use `bytes` for byte-exact `text`, with explicit
  Unicode conversion. Use `None` for absence where unambiguous. Nested
  optionals and opaque payloads that admit `None` need a tag such as
  `Some(None)`. Keep a successful miss distinct from a failed call. Consider
  an exception adapter that preserves diagnostic causes and schema spans
  over the [value result contract](LANGUAGE_SPEC.md#host-results-and-failures).
- **Separate snapshots from handles.** Capture ordinary values recursively,
  for example with immutable records and tuples. A retained result survives
  later edits and store destruction. Opaque handles can share a Python
  object, and rollback cannot undo mutations to that object. Releasing the
  last handle can run a [finalizer](https://docs.python.org/3/reference/datamodel.html#object.__del__).
  Test reentry so it cannot expose a partially applied edit.

## Planning and measurement

For pure Python, try reducing interpreter work per row. A unique two-column
relation might need only a dictionary until a caller asks for rows. Try
grouped dictionaries for joins, set operations for intersections, and sorted
keys per parent for ordered lookups. Preserve [pipeline failures](LANGUAGE_SPEC.md#pipeline-evaluation).
For example, translating a fallible filter followed by `exists` to Python's
`any` can hide a later division by zero.

An exploratory CPython 3.10.12 timing illustrates why plan choice matters.
For one file with 4,096 line starts, a single-pass Python loop finding the
greatest qualifying start took about 542 µs per lookup. A prebuilt tuple of
starts searched with [`bisect_right`](https://docs.python.org/3/library/bisect.html)
and a parallel tuple of ordinals took about 0.54 µs. These were medians of
five runs of handwritten lookup code. They exclude construction, maintenance,
validation and binding costs. Use them only to motivate testing both plans.

Measure writes separately. Copying every container for a one-row update
can dominate even when immutable rows allow shallow copies. Compare staged
changes and undo logs. For Cataclysm, investigate whether the compiler can
prove all ordinary failure checks complete before writing either index in
`swap`. A later failure in an enclosing proc must still undo the swap.

Before choosing a target, replay the [Cataclysm](../schemaforge-cli/tests/fixtures/end-to-end/cataclysm/host.rs)
and [VFS](../schemaforge-cli/tests/fixtures/end-to-end/vfs/host.rs) observations
against idiomatic handwritten Python and both prototypes. Use the Rust scan
store as a reference for results, diagnostics and subsequent state. Compare
setup and teardown, memory, repeated calls, index maintenance, rollback and
the amount of application code needed for equivalent guarantees. Decide
separately whether the consistency benefits justify generation and whether
native execution justifies extension packaging.
