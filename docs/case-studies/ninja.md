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

| Operation, in order | Expected observation |
| --- | --- |
| Prepare two independent wanted jobs with equal priority, IDs 4 and 7, in a depth-one pool | One job is admitted. The first FindWork returns 4. |
| Ask for work again before 4 finishes | No work available. Popping 4 left its reservation in effect. |
| Report that 4 failed, then ask for work | The slot was released. FindWork returns 7. The failure still matters to the overall build. |

The upstream plan tests exercise both success and failure with two
independent edges. [Depth-one test](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build_test.cc#L203-L251)
· [Failure test](https://github.com/ninja-build/ninja/blob/v1.12.1/src/build_test.cc#L423-L466)

**Design test.** Can a generated procedure select the best eligible jobs
and reserve their slots as one change? A scan can count outstanding
reservations and sort the waiting rows. A counter plus queues can implement
the same operations. The caller supplies dependency readiness and computed
priorities, so this test does not require modeling the entire build graph.
