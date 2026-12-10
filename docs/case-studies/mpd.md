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

**Candidate schema.** `append` returns a generated reference for an
occurrence and puts it last in both orders. Unique `position` and
`playback_rank` fields store the two orders. `set_playback` accepts
explicit `(entry, rank)` records and replaces the ranks in one update.
It asserts that the input count matches the queue length and that every
rank is in range. The update requires a match for each entry, so with
the count check every current entry has exactly one assignment. The
unique rank constraint completes the permutation check. The exercise is
maintaining those two dense orders when the visible queue is edited.
[Example source](../../examples/mpd.schemaforge)

| Operation, in order | Expected observation |
| --- | --- |
| Append X, Y, X to an empty queue, receiving IDs a, b, c | a and c are distinct. Visible order is [a,b,c]. |
| Set playback assignments `(c, 0), (a, 1), (b, 2)`, then call `move_entry(c, 0)` | Visible order becomes [c,a,b]. Playback still gives [c,a,b]. Looking up a gives position 1. |
| Call `delete_entry(a)` | Visible and playback orders both give [c,b]. The surviving X has ID c, b has position 1, and a is absent. |

**Design test.** Repeat the move from the same starting queue with
playback order [b,c,a]. The visible result must stay [c,a,b], while
playback still starts with b. This catches an implementation that rebuilds
playback order from the visible positions. The move changes only visible
positions. Deletion removes the occurrence and closes the gap in each
order. A move to a nonexistent position fails before the update. If
`set_playback` receives the wrong number of assignments or an out-of-range
rank, an assertion fails. A missing entry fails the required lookup, and
a repeated rank fails uniqueness. In each case the prior playback order
remains intact.
