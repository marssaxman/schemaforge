# Cataclysm: Dark Days Ahead · creature positions

A turn can refer to a monster by its object, its location, or a temporary
number. In release 0.H, the tracker appends a shared pointer to
`monsters_list` and indexes it in `monsters_by_location`. The temporary
number is the current list offset. Location lookup consults the map and
checks that the object is alive. Removing an object erases its list entry,
and location cleanup checks which object owns the entry before erasing it.
[Lookup, insertion and IDs](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L28-L99)
· [Removal and position swap](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L142-L237)

**Schema sketch.** Keep an ordered roster of monster references and a
partial mapping from absolute square `(x, y, z)` to occupant. For the
live, tracked pair below, each monster occupies one square. The host owns
the monster objects. The upstream swap removes both map entries, changes
the objects' positions, then reinstalls the entries. This makes the swap a
different workload from changing one unique key on one row.

| Operation, in order | Observation |
| --- | --- |
| Add live ordinary monsters A at P and B at Q to an empty tracker | Temporary numbers are 0 and 1. Looking up P finds A. |
| Swap A and B | P finds B, Q finds A, and temporary number 0 still resolves to A. |
| Remove A | Q is empty. B is now at list offset 0. Its location lookup still succeeds. |

**Design test.** Can a single procedure express a simultaneous exchange
of two unique composite keys? A pair of individually checked assignments
fails on the first occupied square. Also try a live hallucination at P.
Upstream can kill it during insertion and keep the dead object in the
roster. It even checks the incoming type's blacklist *after* that call.
A schema promising rollback on rejection needs an explicit boundary for
that host effect. A unique position on every roster row would also rule
out this intermediate game state. [Collision policy](https://github.com/CleverRaven/Cataclysm-DDA/blob/0.H/src/creature_tracker.cpp#L62-L95)
