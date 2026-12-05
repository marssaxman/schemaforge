# Cargo · reasons for a resolved dependency

Cargo 0.83.0 keeps a graph of package IDs in `Resolve`. Each edge carries
a set of dependency declarations. One crate can use another both as a
normal dependency and to build its build script. Construction also takes
a replacement map and derives an inverse map and public-dependency
information. The dependency API offers both the original destinations and
a view that substitutes a replacement ID while preserving the declarations.
[Resolve fields](https://github.com/rust-lang/cargo/blob/0.83.0/src/cargo/core/resolver/resolve.rs#L19-L55)
· [Construction](https://github.com/rust-lang/cargo/blob/0.83.0/src/cargo/core/resolver/resolve.rs#L158-L198)
· [Dependency queries](https://github.com/rust-lang/cargo/blob/0.83.0/src/cargo/core/resolver/resolve.rs#L331-L358)

**Schema sketch.** Use `Package(id)`, `Reason(parent, original_target,
declaration)`, and `Replacement(original, effective)`. The reason key is
the whole triple. A declaration includes more than its kind. Treat full
package IDs and declaration equality as host types for this exercise.
Group reasons by original target before applying the optional substitution.

| Given a constructed resolve | Expected answer |
| --- | --- |
| A uses B via normal declaration N and build declaration K. A uses C via dev-only declaration D. | Raw neighbors of A comprise (B, {N,K}) and (C, {D}). |
| B has a replacement B2 | Effective neighbors comprise (B2, {N,K}) and (C, {D}). The raw query still returns B. |
| Ask for transitive dependencies without replacements | One result for B with a transitive declaration. C is absent. Either N or K can witness B. |

**Design test.** Can the API distinguish “one neighbor with two reasons”
from “two neighbors”? Returning a single arbitrary declaration loses
information for the first query. Returning all witnesses overcounts the
third. A scan implementation can retain the original edge key during
grouping, project the effective target last, and compare unordered sets
in the trace. Dependency solving itself sits upstream of this store.
