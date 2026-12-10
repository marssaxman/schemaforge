# libtorrent · piece availability

A torrent has a fixed set of numbered pieces. The picker needs to know
how many peers have each piece. In v2.0.10 a piece record has a peer
count, and the picker also keeps a common count for seeds (peers with all
pieces). A bulk increment can change every answer with one addition.
When a particular piece loses a contribution and its individual count is
zero, the picker expands one common contribution into individual counts.
It also tracks when its priority ordering needs rebuilding.
[Seed arrivals and departures](https://github.com/arvidn/libtorrent/blob/v2.0.10/src/piece_picker.cpp#L1149-L1224)
· [Partial withdrawal](https://github.com/arvidn/libtorrent/blob/v2.0.10/src/piece_picker.cpp#L1252-L1310)
· [Availability queries](https://github.com/arvidn/libtorrent/blob/v2.0.10/src/piece_picker.cpp#L3301-L3315)

**Candidate schema.** The host calls `add_piece` to register the fixed set
of piece numbers before reporting memberships. It supplies peer IDs and
uses registered piece numbers for point reports and withdrawals. `Piece`
has unique numbers and `Has` has unique `(peer, piece)` pairs. The host
supplies valid transitions for the main trace. The schema relies on the
host for piece-number validity, so these numeric fields need no generated
identities or reference constraints for this trace.
[Example source](../../examples/libtorrent.schemaforge)

`availability()` returns one `u64` count for each registered piece in
ascending piece-number order. The outer query visits every `Piece`, and
the nested query projects one piece number per matching `Has` row.
`count` counts sequence elements, including repeated values from different
peers. A piece with no matching memberships contributes zero.

| Host call, in order | `availability()` afterward |
| --- | --- |
| `add_piece(0)`, `add_piece(1)`, `add_piece(2)` | `[0, 0, 0]` |
| `report_all(A)` | `[1, 1, 1]` |
| `withdraw_piece(A, 1)` | `[1, 0, 1]` |
| `report_piece(B, 1)` | `[1, 1, 1]` |
| `peer_leaves(A)` | `[0, 1, 0]` |

**Design checks.** On a fresh store with the same pieces, replace
`report_all(A)` with three successful `report_piece(A, piece)` calls.
Compare the completed counts and replay the remaining steps. After the
main trace, `report_all(B)` must fail because `(B, 1)` already exists.
The new pairs for pieces 0 and 2 must not survive the failure, so the
counts remain `[0, 1, 0]`. At that same point, repeating `peer_leaves(A)`
selects nothing and succeeds with the counts unchanged.

An optimized plan can fold the common contribution into a scalar until a
partial withdrawal forces expansion. If a schema later exposes *which*
peers have a piece, that plan needs more information. A second query that
uses rarity also needs a tie policy. Upstream tests check that equally
eligible pieces can each be picked. [Seed transition tests](https://github.com/arvidn/libtorrent/blob/v2.0.10/test/test_piece_picker.cpp#L1578-L1612)
· [Rarity and tie tests](https://github.com/arvidn/libtorrent/blob/v2.0.10/test/test_piece_picker.cpp#L470-L496)
