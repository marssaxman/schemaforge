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

**Candidate schema.** `Current` binds a key to an `Entry`. Each acquired
handle is a generated `ref<Pin>`, where the pin row refers to that
particular entry. Replacement changes the key binding and creates a
new pin. Erase removes the key binding, and release removes a pin. The
procs return an owned entry when it has neither a key binding nor a pin.
The host can then run its cleanup. The recorded replacement trace uses
one key and fits without eviction. Capacity policy and eviction order
are outside this candidate's scope.
[Example source](../../examples/leveldb.sf)

| Operation, in order, with positive capacity and room for one entry | Expected observation |
| --- | --- |
| Insert (k, A), retain the returned handle a | a reads A. |
| Insert (k, B), retain the returned handle b | A fresh lookup reads B. Release that lookup's handle. a still reads A. Neither deleter has run. |
| Release a, then erase k | A's deleter ran once. Lookup misses. b still reads B. |
| Release b | B's deleter runs once. |

The upstream tests count destructor calls and also fill the cache with
pinned entries. Capacity can be exceeded when every eviction candidate
is pinned. [Pinned handles and eviction tests](https://github.com/google/leveldb/blob/1.23/util/cache_test.cc#L111-L171)

**Design checks.** A pin is a value the host can keep across store calls.
A proposed query `read_payload(pin)` filters the pin table by identity
and borrows the selected entry's payload for one read. In Rust the result could be
`Option<&Payload>` tied to a shared borrow of the store. The host finishes
using that borrow before the next mutation and can read again through
the same pin afterward. A C++ binding would document the corresponding
validity window for the borrowed value. Syntax for a borrowed query
return remains open.

Read through `a` after rebinding `k` and through `b` after erasing `k`.
Also check that a released pin cannot read, even when its entry is still
current. Dropping each returned entry runs its payload's host cleanup
once. Replacing an unpinned current entry can return it immediately.
