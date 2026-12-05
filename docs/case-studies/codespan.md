# codespan-reporting · source lines

A diagnostic label carries a file ID and byte offsets. The renderer asks
for the corresponding line indices and source ranges. In v0.11.1,
`SimpleFiles` appends a `SimpleFile` to a vector and returns its index.
Each file owns a vector of line starts computed from the source. Lookup
binary-searches those starts. Two files may have the same display name.
[File and line storage](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/files.rs#L251-L345)
· [File IDs and delegation](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/files.rs#L351-L406)
· [Diagnostic caller](https://github.com/brendanzab/codespan/blob/v0.11.1/codespan-reporting/src/term/views.rs#L84-L102)

**Schema sketch.** `File(id, name, source)` and
`Line(file_id, ordinal, start_byte)`. Within a file both ordinal and start
are unique. Add inserts a file and the start 0 plus the byte offset after
every LF. To answer `line_index(file, b)`, select the line in that file
with the greatest start at or below b. For `line_range`, use that line's
start and its successor's start, with source byte length as the final end.

| Operation | Observation |
| --- | --- |
| Add the UTF-8 text `é\nx\n` to the empty store | ID 0. Five bytes and starts at 0, 3, 5. |
| Query bytes 2, 3, 5 and 99 | Line indices 0, 1, 2 and 2. The newline belongs to the preceding line. Beyond EOF the last line wins. |
| Request ranges for lines 1, 2 and 3 | Half-open ranges [3,5) and [5,5), then a line-too-large error. |
| Add an empty file under the same name | ID 1 has one line with range [0,0). ID 0 still has three lines. |

**Design test.** A scan can keep the best qualifying start in one pass.
Require a backend using partitioned binary search to agree even for a
trailing empty line. The host can supply line starts on insertion to try
this query independently of text processing. The renderer needs to
distinguish missing file, invalid line, and a valid empty range.
