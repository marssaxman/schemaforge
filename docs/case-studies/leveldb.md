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

**Candidate schema.** `opaque Payload;` is a copiable host value. It may
be a shared owning handle to a non-copiable resource. `Current` binds a key
to an `Entry`; each acquired `ref<Pin>` refers to that particular entry.
Replacement changes the key binding and creates a new pin. Erase removes
the key binding; release removes a pin. The procs return an Entry value
when it has neither a key binding nor a pin. Entry, optional<Entry> and
InstallResult have ordinary value semantics; constructing or returning
one does not invalidate earlier local values.

The trace observes logical cache retention and final resource cleanup. For
a shared-handle binding, the host relinquishes initial and temporary payload
handles and drops retired results at the indicated cleanup step. Under that
preparation, the original cleanup observations below hold. Any extra handle
retained by the host may keep the resource alive longer; the DSL does not
promise exclusive transfer of a raw Payload or exact temporary copy/drop
counts. This is an explicit adaptation of the upstream API.

The recorded trace uses one key and needs no eviction policy. Capacity and
eviction order are outside this candidate's scope.
[Example source](../../examples/leveldb.schemaforge)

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
`read_payload(pin)` returns an `Option<Payload>` on success in Rust.
A live pin selects its entry's payload. The returned value can survive
replacement, pin release and store destruction. For the deleter trace
above, drop each payload read after observing it. In a separate run, retain
a copy of A across release of its last pin and drop the retired entry.
A subsequent read through that pin misses. The retained copy still reads A
and, with a shared owning handle, delays cleanup until it too is dropped.

Read through `a` after rebinding `k` and through `b` after erasing `k`.
Also check that reading through a released pin returns `none`, even when
its entry is still current. Dropping a returned Entry releases its payload handle; the underlying
resource is cleaned up after its last owning handle is released, if that
is the chosen binding. Replacing an unpinned current Entry can return its
value immediately.
