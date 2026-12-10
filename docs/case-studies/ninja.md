# Ninja · admitting work to a bounded pool

Build edges can have all inputs ready and still wait for a pool slot.
In v1.12.1 a pool maintains its depth, current use, and an ordered set of
delayed edge pointers. The plan has a ready queue. Admitting an edge puts
it in the queue and charges the pool. Finishing releases the charge and
tries to admit more edges, including after a command failure. Depth zero
means unlimited. Each edge costs one unit in this release.
[Pool storage and ordering](https://github.com/ninja-build/ninja/blob/v1.12.1/src/state.h#L40-L92)
· [Capacity accounting](https://github.com/ninja-build/ninja/blob/v1.12.1/src/state.cc#L26-L52)
· [Unit cost](https://github.com/ninja-build/ninja/blob/v1.12.1/src/graph.h#L228-L235)
· [Completion path](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build.cc#L193-L212)

**Schema sketch.** `Pool(id, depth)` and `Job(id, pool, priority, phase)`.
For this slice, the phases are waiting for a slot, ready, running and
finished. A bounded pool charges ready and running jobs. When considering
the initial waiting batch, prefer greater critical-path weight and break
ties by smaller edge ID. Pop the best ready edge when the worker asks.
The scheduling phases here model caller observations across the upstream
containers. [Priority comparison](https://github.com/ninja-build/ninja/blob/v1.12.1/src/graph.h#L388-L406)
· [Initial batch admission](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build.cc#L551-L582)

The host calls `add_job` for each job whose dependencies are ready, then
calls `admit` after staging the batch. `admit` counts the ready and running
jobs in the pool and applies one ordered, limited update to waiting jobs.
At depth zero, the update admits every waiting job. `find_work` marks the
chosen job running before returning it. `finish_job` records either
completion outcome and calls `admit(pool);` to admit waiting jobs within
the same top-level call.
[Example source](../../examples/ninja.schemaforge)

| Operation, in order | Expected observation |
| --- | --- |
| Add jobs 7 and 4 with equal priority to a depth-one pool, then call `admit` | Job 4 is ready and job 7 is waiting. |
| Call `find_work()` | Returns `some(4)`. Job 4 is running. |
| Call `find_work()` again | Returns `none`. Job 4 still holds its slot. |
| Call `finish_job(4, false)`, then `find_work()` | Job 4's recorded outcome is `some(false)`. Job 7 was admitted and the call returns `some(7)`. |

The upstream plan tests exercise both success and failure with two
independent edges. [Depth-one test](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build_test.cc#L203-L251)
· [Failure test](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build_test.cc#L423-L466)

**Design test.** Can a generated procedure select the best eligible jobs
and reserve their slots as one change? A scan can count outstanding
reservations and sort the waiting rows. A counter plus queues can implement
the same operations. The caller supplies dependency readiness and computed
priorities, so this test does not require modeling the entire build graph.
For a depth-zero pool, check that both equally ranked jobs can be returned
before either finishes. For a depth-two pool, check that a higher-priority
job and the smaller ID among two equal-priority jobs are admitted together.
