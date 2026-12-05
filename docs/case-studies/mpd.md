# Music Player Daemon · queue entries and playback order

A client can enqueue the same recording twice, move one occurrence by
ID, and delete the other. MPD v0.23.15 owns an array of queue items, an
ID-to-position table and an array mapping playback rank to queue position.
Moving a queue item shifts its neighbors and repairs their ID mappings.
In random mode it also adjusts the playback permutation for the moved
interval. [Client contract](https://github.com/MusicPlayerDaemon/MPD/blob/v0.23.15/doc/protocol.rst#L683-L698)
· [Representations](https://github.com/MusicPlayerDaemon/MPD/blob/v0.23.15/src/queue/Queue.hxx#L36-L93)
· [Append and move](https://github.com/MusicPlayerDaemon/MPD/blob/v0.23.15/src/queue/Queue.cxx#L83-L150)
· [Repair on delete](https://github.com/MusicPlayerDaemon/MPD/blob/v0.23.15/src/queue/Queue.cxx#L234-L265)

**Schema sketch.** For one queue, use `Entry(id, song, position,
playback_rank)`. Both positions and playback ranks form permutations of
0 through length minus one. Queue ID identifies an occurrence. The host
can supply the initial shuffled order. The exercise is maintaining both
orders when the visible queue is edited.

| Operation, in order | Expected observation |
| --- | --- |
| Append X, Y, X to an empty queue, receiving IDs a, b, c | a and c are distinct. Visible order is [a,b,c]. |
| Given random playback order [c,a,b], move c to visible position 0 | Visible order becomes [c,a,b]. Playback still gives [c,a,b]. Looking up a gives position 1. |
| Delete a by ID | Visible and playback orders both give [c,b]. The surviving X has ID c, b has position 1, and a is absent. |

**Design test.** Repeat the move from the same starting queue with
playback order [b,c,a]. The visible result must stay [c,a,b], while
playback still starts with b. This catches an implementation that rebuilds
playback order from the visible positions. A sequence-valued relation or
explicit dense ranks could both represent these edits. Try stating what
moves with an entry and what the caller can still address after deletion.
