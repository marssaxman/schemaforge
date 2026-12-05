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

**Schema sketch.** A simple reference model uses `Piece(number)` and
`Has(peer, piece)` unique on the pair. Count matching Has rows for every
piece, including pieces with zero matches. For the trace assume the host
sends valid transitions. The production counts compress the information
needed for availability. They need no per-peer membership query in this
slice.

| Operation, in order, for pieces 0 through 2 | Counts in piece-number order |
| --- | --- |
| Peer A reports all pieces | [1,1,1] |
| A withdraws piece 1 | [1,0,1] |
| Peer B reports only piece 1 | [1,1,1] |
| A leaves, withdrawing its remaining pieces 0 and 2 | [0,1,0] |

**Design test.** Compare a bulk operation on all pieces with three
individual updates. Every point count and the full vector must agree. An
optimized plan can fold the common contribution into a scalar until a
partial withdrawal forces expansion. If a schema later exposes *which*
peers have a piece, that plan needs more information. A second query that
uses rarity also needs a tie policy. Upstream tests check that equally
eligible pieces can each be picked. [Seed transition tests](https://github.com/arvidn/libtorrent/blob/v2.0.10/test/test_piece_picker.cpp#L1578-L1612)
· [Rarity and tie tests](https://github.com/arvidn/libtorrent/blob/v2.0.10/test/test_piece_picker.cpp#L470-L496)
