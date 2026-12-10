# codespan-reporting · source lines

A diagnostic label carries a file ID and byte offsets. The renderer asks
for the corresponding line indices and source ranges. In v0.11.1,
`SimpleFiles` appends a `SimpleFile` to a vector and returns its index.
Each file owns a vector of line starts computed from the source. Lookup
binary-searches those starts. Two files may have the same display name.
[File and line storage](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/files.rs#L251-L345)
· [File IDs and delegation](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/files.rs#L351-L406)
· [Diagnostic caller](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/term/views.rs#L84-L102)

**Candidate schema.** `opaque Source;` is a copiable host value. A shared
handle to immutable source text is one possible binding; copying the handle
need not copy the text. The host supplies its UTF-8 byte length
and `LineStart` records with explicit zero-based ordinals. The starts are
0 and the byte offset after each LF, including an LF at the end. `add_file`
inserts a `File`, uses its generated reference to insert all its `Line`
rows, and returns the reference on success. Both edits commit in one proc
call. Within each file, both ordinal and start are unique. To answer
`line_index(file, b)`, select the line in that file with the greatest start
at or below b. `line_range` returns an `optional<ByteRange>` with the
line's start and its successor's start, or the source byte length as the
final end. An invalid line ordinal gives `none`. A valid empty range gives
a present result with equal endpoints.
[Example source](../../examples/codespan.schemaforge)

The demo accepts references issued by the same store, which keeps every
file it has added. A host that exposes numeric IDs can report a missing
file when looking up a reference, and can map a missing range to its own
invalid-line error. The demo exercises the lookup and range behavior with
the generated API. `read_source(id)` returns an `optional<Source>`. A matching
file yields a source value that the caller can still use after adding
another file or dropping the store. A missing file yields `none`.

| Operation | Observation |
| --- | --- |
| Add the UTF-8 text `é\nx\n` to the empty store | Reference `f0`. Five bytes and `(ordinal, start)` records `(0, 0)`, `(1, 3)`, `(2, 5)`. |
| Query bytes 2, 3, 5 and 99 | Line indices 0, 1, 2 and 2. The newline belongs to the preceding line. Beyond EOF the last line wins. |
| Request ranges for lines 1, 2 and 3 | Half-open ranges [3,5) and [5,5), then `none`. |
| Add an empty file under the same name | A distinct reference `f1` has one line with range [0,0). `f0` still has three lines. |

**Design test.** A scan can keep the best qualifying start in one pass.
Require a backend using partitioned binary search to agree even for a
trailing empty line. A duplicate ordinal or start in an `add_file` call
fails the line insert and rolls back the earlier file insert. Check that
the valid empty range is present even though it contains no bytes.
