# LevelDB · pinned cache entries

A caller can hold a cache handle while another operation replaces or erases
the key. In 1.23, each cache shard has a key lookup table, a list of entries
held only by the cache, and a list also held by clients. An entry records a
value, charge, reference count, membership flag and deleter. Lookup takes a
reference. Replacement removes the old entry from the key table and its
charge from cache usage. The deleter runs when the last reference goes.
[Cache API](https://github.com/google/leveldb/blob/1.23/include/leveldb/cache.h#L36-L94)
· [Lists and reference transitions](https://github.com/google/leveldb/blob/1.23/util/cache.cc#L180-L239)
· [Lookup, replacement and erase](https://github.com/google/leveldb/blob/1.23/util/cache.cc#L253-L322)

**Schema sketch.** For one shard, use `Entry(entry_id, payload, charge)`,
`Current(key unique, entry_id)`, and client pins referring to entry IDs.
A handle identifies an entry incarnation. Lookup creates a pin, erase
removes the current binding, and release drops a pin. An entry is
reclaimable once it has neither membership nor pins. Charge sums over
current entries. For eviction, take the current unpinned entry that has waited longest
since its last client released it.

| Operation, in order, with positive capacity and room for one entry | Expected observation |
| --- | --- |
| Insert (k, A), retain the returned handle a | a reads A. |
| Insert (k, B), retain the returned handle b | A fresh lookup reads B. Release that lookup's handle. a still reads A. Neither deleter has run. |
| Release a, then erase k | A's deleter ran once. Lookup misses. b still reads B. |
| Release b | B's deleter runs once. |

The upstream tests count destructor calls and also fill the cache with
pinned entries. Capacity can be exceeded when every eviction candidate
is pinned. [Pinned handles and eviction tests](https://github.com/google/leveldb/blob/1.23/util/cache_test.cc#L111-L171)

**Design test.** A Rust borrow tied to the whole store would prevent the
second insert while a is live. An integer key used as the handle would
silently retarget a to B. Try an independently owned handle or leave pin
management with the host and generate only the current-key relation.
Evaluate each boundary by whether a caller can run this exact trace,
including cleanup timing. Persistence and the disk engine play no role.
