# Isolated compiler pass fixtures

Each input fixture starts at the registered pass's input IR. The corresponding
logical KDL describes the expected tree independently of the DSL parser and
schema resolver.

| Pass | Fixture | Coverage |
| --- | --- | --- |
| `lower-logical` | [Declarations and values](lower-logical/declarations-and-values.schema.kdl) | Declaration order and types, identities and unique keys, record and enum values, field reads, scoped locals, initializer and operand order, literals, optional values, query calls, and spans. |
| `lower-logical` | [Predicates and count](lower-logical/predicates-and-count.schema.kdl) | Scalar comparisons, boolean operations, sequence membership and count, and optional presence. |

The declarations and values fixture also supplies inputs for schema boundary
diagnostics in [logical_ir.rs](../../tests/logical_ir.rs).
