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

**Candidate schema.** `Path` retains its generated reference across
deletion and recreation. `Pending` refers to that row and has one event
per path. `put` and `remove` derive the event from the current path state,
then combine it with the existing pending event in the same proc. A
replacement keeps the first event's ticket. `drain` takes the pending
rows in ticket order. Path lookup hides deleted files and marks excluded
ones. Iteration selects existing files. The host supplies normalized
paths, content hashes and opaque content. `put` and `remove` return a
Boolean. They discard unused and superseded contents on success. The
drain returns `seq<Pending>`, using the table name as the element type.
[Example source](../../examples/vfs.sf)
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
ownership, inject a failure after replacing a pending row, and after
taking a batch. In either case the original pending rows still own their
contents when the call fails. A successful drain moves each payload to
the caller exactly once.
