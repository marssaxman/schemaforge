# Small databases in C++ and Rust projects

Each link opens a workload with its upstream implementation, a small logical
schema, and a sequence of calls with expected answers. The schemas are design
sketches. The traces use invented data and describe observations you can
replay against a proposed API. [people.sf](../../examples/people.sf) is
an additional small example of the v1 draft.

The host creates a store from a schema and runs its queries and procs on
that store. Each store holds the data for one instance of the schema.

Each study also has a same-named `.sf` candidate in the examples directory.
These files contain the parts that can currently be sketched in the draft
grammar, with TODO comments for operations and semantics still under design.
They are inputs for language design and future compiler tests. The
prototype parser targets earlier syntax exercised by its own fixtures.

The source links point to the releases inspected. The codespan trace was
replayed against its released Rust module. The other traces were checked
by reading the cited implementations, with upstream tests linked where
they exercise the behavior.

| Workload | Operation to try in a design review | Contract it exercises |
| --- | --- | --- |
| [Cataclysm creature tracker](cataclysm.md) · [schema](../../examples/cataclysm.sf) · C++ | Swap the occupants of two occupied squares | Uniqueness across a multi-row edit, temporary IDs |
| [codespan-reporting source lines](codespan.md) · [schema](../../examples/codespan.sf) · Rust | Find the line containing an offset at end of file | Ordered lookup within a parent, empty ranges |
| [Cargo resolved dependencies](cargo.md) · [schema](../../examples/cargo.sf) · Rust | Ask why one package depends on another | Grouped results, multiple declarations per pair, alternate views |
| [Dear ImGui selection](imgui.md) · [schema](../../examples/imgui.sf) · C++ | Select a range, reorder the view, then deselect one item | View positions, persistent IDs, ordered batch effects |
| [rust-analyzer VFS](vfs.md) · [schema](../../examples/vfs.sf) · Rust | Delete and recreate a file between drains | Identity across absence, coalesced changes, consuming reads |
| [ripgrep ignore rules](ripgrep.md) · [schema](../../examples/ripgrep.sf) · Rust | Explain which of several matching rules wins | Precedence, host predicates, provenance |
| [Music Player Daemon queue](mpd.md) · [schema](../../examples/mpd.sf) · C++ | Move one of two copies of the same song | Occurrence identity and independent permutations |
| [libtorrent piece availability](libtorrent.md) · [schema](../../examples/libtorrent.sf) · C++ | Withdraw one piece from a peer that had every piece | Bulk changes, zero counts, compressed aggregates |
| [Ninja pools](ninja.md) · [schema](../../examples/ninja.sf) · C++ | Finish a failed job while another waits for its slot | Ordered admission, reservation lifetime, aggregate bounds |
| [LevelDB cache](leveldb.md) · [schema](../../examples/leveldb.sf) · C++ | Replace a key while a reader holds the old entry | Membership, handle lifetime, delayed destruction |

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
   checked on the final state, ordered application of inputs, and transfer
   of owned results respectively. Each can be tested in one thread before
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

The [language design discussion](../../plan/LANGUAGE_SPEC.md) works through all ten
traces in a shared candidate notation. It records the agreed semantics for
procedures, query ordering, and payload transfer on deletion.

The [grammar draft](../../plan/GRAMMAR.md) proposes concrete syntax and maps
its unfinished constructs to the case studies.
