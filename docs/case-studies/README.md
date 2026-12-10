# Small databases in C++ and Rust projects

Each link opens a workload with its upstream implementation, a small logical
schema, and a sequence of calls with expected answers. The schemas are design
sketches. The traces use invented data and describe observations you can
replay against a proposed API. [people.schemaforge](../../examples/people.schemaforge) is
an additional small example of the v1 draft.

The host creates a store from a schema and runs its queries and procs on
that store. Each store holds the data for one instance of the schema.

Each study also has a same-named `.schemaforge` candidate in the examples directory.
These files contain candidate operations for the recorded traces. Their
semantic contracts and acceptance observations are still under review.
They are inputs for language design and future compiler tests. The
prototype parser targets earlier syntax exercised by its own fixtures.

The source links point to the releases inspected. The codespan trace was
replayed against its released Rust module. The other traces were checked
by reading the cited implementations, with upstream tests linked where
they exercise the behavior.

| Workload | Operation to try in a design review | Contract it exercises |
| --- | --- | --- |
| [Cataclysm creature tracker](cataclysm.md) · [schema](../../examples/cataclysm.schemaforge) · C++ | Swap the occupants of two occupied squares | Uniqueness across a multi-row edit, temporary IDs |
| [codespan-reporting source lines](codespan.md) · [schema](../../examples/codespan.schemaforge) · Rust | Find the line containing an offset at end of file | Ordered lookup within a parent, empty ranges |
| [Cargo resolved dependencies](cargo.md) · [schema](../../examples/cargo.schemaforge) · Rust | Ask why one package depends on another | Grouped results, multiple declarations per pair, alternate views |
| [Dear ImGui selection](imgui.md) · [schema](../../examples/imgui.schemaforge) · C++ | Select a range, reorder the view, then deselect one item | View positions, persistent IDs, ordered batch effects |
| [rust-analyzer VFS](vfs.md) · [schema](../../examples/vfs.schemaforge) · Rust | Delete and recreate a file between drains | Identity across absence, coalesced changes, ordered drains |
| [ripgrep ignore rules](ripgrep.md) · [schema](../../examples/ripgrep.schemaforge) · Rust | Explain which of several matching rules wins | Precedence, host predicates, provenance |
| [Music Player Daemon queue](mpd.md) · [schema](../../examples/mpd.schemaforge) · C++ | Move one of two copies of the same song | Occurrence identity and independent permutations |
| [libtorrent piece availability](libtorrent.md) · [schema](../../examples/libtorrent.schemaforge) · C++ | Withdraw one piece from a peer that had every piece | Bulk changes, zero counts, compressed aggregates |
| [Ninja pools](ninja.md) · [schema](../../examples/ninja.schemaforge) · C++ | Finish a failed job while another waits for its slot | Ordered admission, reservation lifetime, aggregate bounds |
| [LevelDB cache](leveldb.md) · [schema](../../examples/leveldb.schemaforge) · C++ | Replace a key while a reader holds the old entry | Membership, handle lifetime, delayed destruction |

## Design decisions these cases can settle

1. **What proves a single result?** The file registry has a unique path.
   codespan can have many qualifying line starts, yet one greatest start.
   ripgrep also picks one winner, and can return no match. Try expressing
   both with a filter, explicit precedence and a one-row result. Check whether
   the caller needs a tie-breaker to select a specific row.
2. **What does an ID survive?** Reorder the ImGui view, erase the first
   monster in Cataclysm, and recreate a VFS path. Each uses small integers
   somewhere, yet the three callers need different answers. Specify which
   operations invalidate a handle before choosing vector offsets as its
   representation.
3. **What is the unit of mutation?** Try a two-row position swap, two
   overlapping selection requests, and a VFS drain. These need a constraint
   checked on the final state, ordered application of inputs, and removal
   of precisely the rows returned by the drain, respectively. Each can be tested in one thread before
   considering concurrent transactions.
4. **What shape does a query return?** Cargo callers can inspect several
   declarations for one neighbor. Compare a flat projection, a grouped
   result, and two fixed queries joined by the caller. Check the number of
   neighbors *and* the number of reasons in the Cargo trace.
5. **Where does host code belong?** Try passing ripgrep's candidate rule
   IDs into a generated query. Then try returning the entries retired by
   a cache operation to a host that owns their cleanup. These experiments
   expose the cost of the boundary without requiring a glob language or a
   destructor language.

The [grammar](../GRAMMAR.md) defines the syntax used here. The
[language specification](../LANGUAGE_SPEC.md) describes the store and host contracts.
