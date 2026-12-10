# rust-analyzer · file changes between analysis cycles

In the 2025-02-17 release, the VFS interns a path in an indexed set,
stores the file's state in a vector at that ID, and keeps at most one
pending change per ID in an `IndexMap`. The live state carries a content
hash. Pending creates and modifications own the bytes needed by the
consumer. The analysis loop takes the pending map to process a batch.
[Path interner](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/vfs/src/path_interner.rs#L11-L43)
· [State and changes](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/vfs/src/lib.rs#L91-L115)
· [Mutation and drain](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/vfs/src/lib.rs#L216-L308)
· [Analysis caller](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/rust-analyzer/src/global_state.rs#L302-L365)

**Candidate schema.** `opaque Contents;` is a copiable host value, such as
a shared owning handle to bytes. Reusing it in several fields or calls is
permitted and need not copy the underlying byte buffer. `Path` retains its
generated reference across deletion and recreation. `Pending` refers to
that row and has one event per path. `put` and `remove` combine the new
change with the pending event in the same proc, preserving its first ticket. In `record_change`, the existing ticket and
the incremented ticket have type `u64`. The first-ticket literal `0`
therefore also takes type `u64`.
`drain` removes pending rows and returns their values in ticket order.

The host supplies normalized paths, hashes and content values. It calls
`put`, `remove`, `add_excluded` and `drain` for this trace. The
`record_change` helper expects a live path and event metadata consistent
with the path edit in the calling proc. `put` and `remove`
return Boolean results and discard unused/superseded values on success.
The return type seq<Pending>, its rows and optional<Contents> fields have
ordinary value semantics. some(contents), the nested record_change call,
insert and return require no ownership-use analysis or move operation.
Rollback restores the store values. A failed call returns only a diagnostic.
A caller that needs the new contents for retry keeps a copy before calling.

For shared handles, discarding a pending/input value releases that handle;
other retained handles may keep the bytes alive. The trace compares bytes,
logical changes and ticket order, without promising raw-resource exclusive
transfer, exact copy counts or a fixed destructor order.
[Example source](../../examples/vfs.schemaforge)
[Lookup and iteration](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/vfs/src/lib.rs#L176-L208)

| Operation, in order, on one path | Expected observation |
| --- | --- |
| Set new contents A, then B with a different hash | Both calls report change. Drain returns one Create carrying B and an ID f. A second drain is empty. |
| Submit B again | The call reports no change. There is nothing to drain. |
| Delete, inspect, then recreate with C before draining | Lookup misses during deletion. Recreated path has ID f. Drain yields one Modify carrying C. |
| Starting with a *fresh* path, create and delete before draining | Drain yields a Delete for that ID, even though lookup misses at both batch boundaries. |

**Design checks.** The last row distinguishes the event fold from a diff
of two snapshots. With pending changes for two paths, a later replacement
keeps its original place in the drain order. Writes and removals for an
excluded path leave its state and pending changes alone. To exercise
rollback, inject a failure after replacing a pending row, and after
taking a batch. In either case the original pending row values and contents
are restored when the call fails. A successful drain returns the expected
content values and empties Pending; the host owns its returned handles,
which may share resources with handles retained elsewhere.
