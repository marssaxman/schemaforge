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

**Candidate schema.** The host registers packages and supplies canonical
IDs for packages and full declarations. It can use those IDs to recover
the original values. `Reason(parent, target, declaration)` is unique on
the whole triple, and `Replacement` is unique on its original ID.

`neighbors` selects one row per original package with reasons from the
requested parent. A nested lookup collects those declarations. The named
`Neighbor` result contains a sequence of declaration IDs, so it can be
returned to the host but cannot itself be stored in a table field. The result
carries the original ID and a target ID, which can reflect a replacement.
`transitive_neighbors` returns one qualifying declaration per original
target with any transitive reason. It chooses the smallest declaration
ID as a reproducible witness for this demo.
[Example source](../../examples/cargo.schemaforge)

| Given a constructed resolve | Expected answer |
| --- | --- |
| A uses B via normal declaration N and build declaration K. A uses C via dev-only declaration D. Call `neighbors(A, false)`. | Raw neighbors comprise (B, {N,K}) and (C, {D}). |
| B has a replacement B2. Call `neighbors(A, true)`. | Effective neighbors comprise (B2, {N,K}) and (C, {D}). The raw query still returns B. |
| Call `transitive_neighbors(A)`. | One result for B with a transitive declaration, chosen by declaration ID. C is absent. |

**Design checks.** One neighbor can have multiple reasons. If both B and C
are replaced by B2, the result still has two neighbors, each with its own
original target and declarations. A package with no reasons for the
requested parent contributes no result. Compare groups by original ID and
declarations by membership, since these queries promise no sort order.
The host supplies the result of dependency solving.
