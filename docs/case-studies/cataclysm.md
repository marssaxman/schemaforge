# Cataclysm: Dark Days Ahead · creature positions

A turn can refer to a monster by its object, its location, or a temporary
number. In release 0.H, the tracker appends a shared pointer to
`monsters_list` and indexes it in `monsters_by_location`. The temporary
number is the current list offset. Location lookup consults the map and
checks that the object is alive. Removing an object erases its list entry,
and location cleanup checks which object owns the entry before erasing it.
[Lookup, insertion and IDs](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L28-L99)
· [Removal and position swap](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L142-L237)

**Candidate schema.** The host owns the monster objects and supplies their
IDs. The roster assigns the next dense temporary number when a monster
is added. `Occupant` maps the absolute square `(x, y, z)` to a live tracked
monster. `swap` changes both squares in one update, leaving the roster
numbers alone. `remove` removes the occupancy and roster rows, then shifts
later roster numbers down. The walkthrough covers ordinary live monsters.
[Example source](../../examples/cataclysm.schemaforge)

| Operation, in order | Observation |
| --- | --- |
| Call `add(A, P)` and `add(B, Q)` in an empty tracker | Temporary numbers are 0 and 1. Looking up P finds A. |
| Call `swap(A, B)` | P finds B, Q finds A, and temporary number 0 still resolves to A. |
| Call `remove(A)` | Q is empty. B is now at list offset 0. Its location lookup still succeeds. |

**Design checks.** The square swap has to check uniqueness after both
assignments. A pair of individually checked updates fails on the first
occupied square. Adding to an occupied square fails and rolls back the
roster insert. Swapping with a missing monster fails at the lookup before
editing either row.

Upstream can also kill a hallucination during insertion, keep the dead
object on the roster, and then reject the incoming monster. That path
includes a host game effect. The candidate exercises rollback for the
tracker edits and leaves those game effects to the host.
[Upstream collision policy](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L62-L95)
