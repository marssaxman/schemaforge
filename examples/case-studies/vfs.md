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

**Schema sketch.** `Path(id, path unique, state)` retains interned IDs.
State is existing(hash), deleted, or excluded. `Pending(id unique, change)`
refers to Path. A content update folds an incoming change into the pending
row. A drain transfers all pending rows. Path lookup hides deleted files
and marks excluded ones. Iteration selects existing files.
[Lookup and iteration](https://github.com/rust-lang/rust-analyzer/blob/2025-02-17/crates/vfs/src/lib.rs#L176-L208)

| Operation, in order, on one path | Expected observation |
| --- | --- |
| Set new contents A, then B with a different hash | Both calls report change. Drain returns one Create carrying B and an ID f. A second drain is empty. |
| Submit B again | The call reports no change. There is nothing to drain. |
| Delete, inspect, then recreate with C before draining | Lookup misses during deletion. Recreated path has ID f. Drain yields one Modify carrying C. |
| Starting with a *fresh* path, create and delete before draining | Drain yields a Delete for that ID, even though lookup misses at both batch boundaries. |

**Design test.** The last row distinguishes upstream's event fold from a
diff of two snapshots. Can a procedure read one row, update it, merge a
second keyed row, and later move a batch of owned payloads out? Keeping
the path key stable across deletion is part of this workload. That same
choice would produce the wrong temporary-number behavior in the creature
tracker.
