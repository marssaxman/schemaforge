# Schemaforge v1 language specification

Schema source files must be valid UTF-8. A schema declares types, tables and operations. A host creates a **store**
from the schema and calls its queries and procedures. Each store has its own
tables and identities. A query reads the store. A procedure (`proc`) can
change it. The result of a call, its diagnostic on failure and the store state
visible to subsequent calls form the observable contract.

This is the v1 draft. The [grammar](GRAMMAR.md) defines source syntax.

## Dialect header

Every source file must begin with a dialect header, followed by its schema
declaration. Whitespace and comments may precede the header. In v1 the
header is `dialect 1;`. Its number selects the language rules for the entire
file. A missing header is a source error. An unsupported dialect is a
source error whose diagnostic identifies the requested and supported
dialects. After the header, `dialect` is an ordinary identifier.

## Names and scope

A name may be declared only once in a given namespace. Each record has
its own field namespace, each table has one shared by its identity and
data fields, and each enum has its own member namespace. For example,
`enum(Ready, Ready)` and `table Job { identity id, id: i64 }` are static
errors. Separate tables may each declare a field named `id`.

Each schema has one namespace for declarations introduced by `type`,
`opaque`, `table`, `query` and `proc`. Each name can occur only once
among those declarations, regardless of declaration order or parameter
types. For example, a record type named `Address` and a query named
`Address` in the same schema are a compile-time error. A table name
also denotes its row type through the same declaration. All top-level
declarations are visible throughout the schema.

The built-in scalar type names (`bool`, `text` and the eight integer
types), `some` and `count` are predeclared in that namespace.
A declaration such as `proc count` is a duplicate-name error. These names
are ordinary identifier tokens, so a table can declare a field named
`count`.

A parameter, `let` binding or row alias must have a different name from
every declaration and predeclared name in its schema. It must also be
distinct from value bindings in the same or an enclosing scope. For
example, `let count = count(xs);` is a name-resolution error because
`count` names a built-in. With `let total = count(xs);`, the call names
the built-in and `total` names its result.

A `let` binding is immutable and becomes visible after its initializer. Its optional type
annotation supplies the expected type. A nested query may refer to enclosing
parameters, locals and query rows. A row binding is local to its pipeline
and qualifies field reads, as in `file.path`.

In `update` and `delete`, `as p` binds the current row so expressions
can read its fields as `p.field`. Omitting the alias leaves the current row
unbound. Bare names in expressions follow ordinary lexical scope. For example,
`limit` is evaluated outside the
current row’s scope even when the edit declares an alias.

In `set field = expr` and `insert T { field = expr }`, each field label
names a data field of the destination table. For a proc parameter
`active: bool`, `update Person set active = active;` sets the field on
every row to the parameter value. To delete rows by their stored value,
write `delete Person as p where p.active;`. With the same parameter,
`delete Person where active;` deletes all rows when the parameter is true
and none when it is false.

For a table `Stats` with a `count: u64` field and a sequence parameter
`xs`, both `insert Stats { count = count(xs) };` and
`update Stats set count = count(xs);` write the sequence length to that
field. Reading its stored value in an update requires a row binding, as in
`update Stats as s set count = s.count + 1;`.

The entire program is checked, including unused declarations, unreachable
branches and operands skipped at runtime. An unused binding is valid.
Static checks include name resolution, types and statically invalid operations.

## Types and values

Where the grammar calls for a type expression, any well-formed type
expression is allowed, subject to the rules of the enclosing construct.
For example, `table Job { phase: enum(Ready, Busy) }` is valid. Naming an
enum allows its members to be written as `Phase.Ready`; an inline enum
needs no declaration name.

Two anonymous enum types are identical when their member names match in
declaration order. This is the ordinary type check for assignment, argument
passing and equality. For example, a field of type `enum(Ready, Busy)` can
be passed to a parameter of type `enum(Ready, Busy)`. A parameter of type
`enum(Busy, Ready)` or of named type `Phase` declared as
`type Phase = enum(Ready, Busy);` rejects that field. Member expressions
require a type name, so an anonymous enum value can be copied or compared
even though its members cannot be spelled directly.

Two anonymous record types are identical if they have the same field names
and the type of each field matches by name. For example, a parameter of
type `{ x: i64, y: u8 }` accepts a value of type `{ y: u8, x: i64 }`.
Changing `y` to `i64` or renaming it to `z` produces a different type.
The same rule applies recursively to anonymous record fields.

A declaration `type Name = Base;` defines a distinct specialization of
`Base`, including when `Base` is itself a named type. Two differently named types with identical fields remain
distinct. Operations on two values of the same named scalar type follow
the underlying scalar rules. An operation returning the underlying scalar
retains the named type. Comparisons of concrete values produce `bool`.
Concrete values of distinct types require explicit conversion.

| Type | Values and operations |
| --- | --- |
| Integer | Checked arithmetic, equality and ordering. Division truncates toward zero. A nonzero remainder has the dividend's sign. Zero divisors, out-of-range results and signed minimum divided by or taken modulo −1 fail. |
| `bool` | Equality, inequality, `and`, `or` and `not`. Conditions accept Boolean-derived types. Numbers and optionals have no implicit truth value. |
| `text` | Uses UTF-8 by convention. Schemaforge preserves host-supplied bytes, including malformed sequences, without validation or replacement. Equality compares bytes exactly. Order compares unsigned bytes lexicographically. Comparisons perform no normalization or case folding. |
| `enum(A, B, …)` | Symbolic members such as `Phase.Ready`, with equality and inequality. Members have no numeric representation in the language and no ordering. |
| Record | Named fields. Values of the same record type support equality when every field supports equality. Compare corresponding values by field name. |
| `opaque Name;` | A copiable host value. The DSL can store, select and return it. Copying provides no equality, ordering, serialization or access to its internals. |
| `optional<T>` | Absent or present with a value of type `T`. Equality requires element equality. Two absent values are equal. No ordering. |
| `seq<T>` | An ordered sequence that preserves duplicates. Equality requires equal lengths and equal corresponding elements. No ordering comparison. |
| `ref<Table>` | A store-scoped identity. References to the same table support equality and inequality. They have no ordering, arithmetic or cross-type cast. |
| Table row | The table name also names its row type. A whole-row result carries its origin identity if the table declares one. Whole rows have no equality operation. |

Ordinary values can be reused. Reading a field, selecting a stored opaque
value, subscripting a sequence, passing an argument, inserting a value and
returning a result all leave other bindings usable. This applies recursively
to records, optionals, sequences and rows. A host may implement a large
opaque value as a copiable owning handle. Copying the handle need not copy
the underlying resource. Cleanup follows the host value's lifetime.

### Value type definitions

Value type definitions must be acyclic. Follow defining type names, record
fields, optional elements and sequence elements. Reaching the type being
defined again is a compile-time error, including in an unused declaration.
This rule applies even if a particular value could use `none` or `[]` to
end the nesting.

| Declarations | Result |
| --- | --- |
| `type A = B; type B = i64;` | Valid forward reference. |
| `type A = B; type B = A;` | Invalid cycle through names. |
| `type Tree = { children: seq<Tree> };` | Invalid cycle through a field and its sequence element. |
| `type A = { b: optional<B> }; type B = { a: A };` | Invalid mutual containment. |
| `table Node { identity id, parent: optional<ref<Node>> }` | Valid. The field holds a row identity. The value-type check stops at `ref<Node>`. |

The target of a reference must still resolve to an identity-bearing table.
The same rule permits references between two such tables. Schemaforge
treats an opaque host value as a leaf.

### Built-in integers

V1 has eight built-in integer types. Their inclusive ranges are the same
on every host.

| Signed type | Range | Unsigned type | Range |
| --- | --- | --- | --- |
| `i8` | -128 to 127 | `u8` | 0 to 255 |
| `i16` | -32,768 to 32,767 | `u16` | 0 to 65,535 |
| `i32` | -2,147,483,648 to 2,147,483,647 | `u32` | 0 to 4,294,967,295 |
| `i64` | -9,223,372,036,854,775,808 to 9,223,372,036,854,775,807 | `u64` | 0 to 18,446,744,073,709,551,615 |

These bounds apply when adapting a literal, checking an arithmetic result
or performing a supported numeric cast. For example, `let x: u8 = 255;`
is valid and `let x: u8 = 256;` is a compile-time error. An unconstrained
integer literal local still defaults to `i64`; sequence counts have type
`u64`.

### Literals, construction and conversions

Integer, Boolean and text literals adapt to a compatible expected type,
including a named type. An unconstrained local initialized by such a literal
defaults to `i64`, `bool` or `text`, respectively. A concrete integer operand
provides the type for its literal counterpart. A literal that cannot fit
that type is a compile-time error. Literal-only operations produce literal
results before adaptation. For example, `let n: i8 = (127 + 1) - 1;`
succeeds. A comparison of literal values yields a Boolean literal result.
Optimization does not change a concrete expression's type.

Named integer, Boolean, text, enum, sequence, optional and reference types have one-argument constructors,
as do specializations of opaque types.
For `type Name = Base;`, the argument is checked as a parameter of type
`Base`, and the result has type `Name`. The expected argument type is the
exact defining type expression, including when it names another type.

For example, with `type Offset = i64;`, both `Offset(7)` and `Offset(n)`
for an `i64` parameter `n` are valid. For a `u32` parameter `u`,
`Offset(u)` is a type error. The explicit conversion is `cast<Offset>(u)`.
With a further declaration `type Position = Offset;`, `Position(Offset(n))`
is valid. A concrete `i64` alone cannot satisfy that `Offset` parameter.

Given `type Phase = enum(Ready, Busy);` and `type JobPhase = Phase;`,
`JobPhase.Ready` selects the member directly and has type `JobPhase`.
For a value `p` of type `Phase`, `JobPhase(p)` preserves its member and
produces a `JobPhase`. Thus `JobPhase(Phase.Ready) == JobPhase.Ready` is
true. Comparing `Phase.Ready == JobPhase.Ready` is a type error.

With `type Scores = seq<i64>;`, the parameter type is `seq<i64>`.
`Scores([])` and `Scores([1, 2])` both produce a `Scores` value.
Passing a `seq<u32>` is a type error. With `type MaybeScore = optional<i64>;`,
both `MaybeScore(none)` and `MaybeScore(some(7))` type-check. The expected
optional type supplies the element type for `some(7)`. `MaybeScore(7)`
is a type error because a bare integer does not implicitly become present.

With `type Owner = ref<Person>;`, `Owner(p)` accepts a `ref<Person>` and
returns an `Owner` with the same store and row identity. Construction does
not look up the row. A row value, an integer or a reference to another
table fails the argument type check. With `type Lead = Owner;`,
`Lead(Owner(p))` is valid and `Lead(p)` is a type error.

Given `opaque Payload;` and `type Attachment = Payload;`, `Attachment(p)`
takes an existing `Payload` and produces an `Attachment`. The original
`p` remains usable. The result has the same opaque copy semantics and
supports neither field access nor equality. The host supplies the initial
`Payload` value.

A record initializer takes its type from its immediate context, such as a
parameter, an annotated local, or a field being initialized. Supply each
field exactly once, including optional fields, in any order.

A named record constructor takes one argument of its immediately defining
type. A field initializer supplies that argument in `Point({ x = 2, y = 3 })`.
Given `type ScreenPoint = Point;` and `p: Point`, `ScreenPoint(p)` produces
a `ScreenPoint` with the same field values. A value of a separately named
record type with identical fields fails the argument type check.
A query projection that needs record type context must supply it, for
example by using the constructor.

`some(x)` constructs a present optional. There is no implicit wrapping
or flattening. `none` needs a known optional type, and `some(4)` needs a
determinable element type. Two context-free cases have defined results:
`exists none` is false, and `none == none` is true. An optional projection
under `maybe_one` distinguishes no matching row from a matching row with
an absent field.

Sequence literals take an expected sequence type. A bare `[]` needs
context. In `x in []`, a concrete `x: T` supplies `seq<T>` for the right
operand. Compatible literal operands also support compile-time membership.
Membership uses equality. Empty sequences yield false and duplicate matches
do not change the answer. Use `not (x in xs)` for negation.

### Scalar casts

The complete v1 rule for `cast<T>(x)` is that the source and destination
must both be integers, both Booleans, or both text values. A named type belongs to
the family of its underlying scalar. A cross-family cast is a compile-time
type error, regardless of the operand's value. For example,
`cast<i64>(true)`, `cast<bool>(0)` and `cast<u8>("42")` are invalid.

Enums, opaque types, references, rows, records, optionals and sequences
are outside these families. Casting any of them is a compile-time type
error, even to the same type. For example, `cast<optional<u64>>(x)`
cannot convert an `optional<u8>` elementwise. Named records use the one-argument constructor described above.

Within the text family, a cast preserves the exact bytes. Given
`type FileName = text;` and `type Label = text;`, `cast<Label>(name)`
accepts a `FileName` and returns the same text as a `Label`. Within the
Boolean family, a cast preserves true or false. Given `type Enabled = bool;`,
`cast<Enabled>(false)` produces an `Enabled` value, and casting it back to
`bool` yields false. Both conversions are exact for every source value.

#### Integer casts

`cast<T>(x)` accepts every integer source and integer destination, including
distinct named integer types. The result has type `T` and preserves the
mathematical value of `x`. The destination's underlying integer range
determines whether the value fits. Widening, narrowing and signedness
changes all use this rule.

For example, given `type Offset = i64;` and `type Slot = u8;`,
`cast<Slot>(offset)` converts an `Offset` parameter with value 255 to a
`Slot` with value 255. Values −1 and 256 fail at runtime. A literal cast
such as `cast<u8>(256)` is a compile-time error, even in a skipped branch.
Concrete integer values still require an explicit cast between distinct types.

### Constant folding

Apply the ordinary typing rules first. The compiler must fold operations
on literal constants, including nested operations whose operands fold to
constants. Each operation uses its assigned operand and result types.
A literal-only integer result adapts after evaluation. An explicit cast
produces a concrete type, which subsequent folding must respect.

A value check fails at compile time when the literals determine its
failure. For example, `let n: u8 = 255 + 1;` fails when the result adapts
to `u8`, and `cast<u8>(255) + 1` fails in checked `u8` addition. With
`let n: u8 = 255;`, the expression `n + 1` type-checks and overflows
when evaluated. Reading a binding is outside mandatory literal folding,
even when its initializer is a literal.

Apply the static checks to every subexpression, including skipped branches.
When a check depends on a runtime value, the failure occurs only if the
operation executes. Optimization preserves source acceptance, expression
types and observable failures.

For integer division and
remainder, a divisor that folds to zero is a compile-time error, even if
the dividend is a runtime value or the operation appears in a skipped
operand. For example, both `n / (2 - 2)` and `false and (1 % 0 == 0)`
are rejected. Every other zero divisor causes a runtime failure when the
operation executes. With `let d = 0;`, the expression `n / d` type-checks
for `n: i64` and fails if evaluated. Constant propagation through a local
binding cannot change whether the schema is accepted.

### Presence, sequences and control flow

`exists` tests optional presence, sequence nonemptiness or reference liveness,
according to the operand type. On `optional<ref<T>>` it tests presence.
`require` extracts the contained value and fails on absence. `count(xs)`
returns the number of occurrences as a checked `u64`. A subscript is
zero-based and checked against both bounds. Index expressions accept
integer literals and built-in integer types. Cast a distinct named integer
to a built-in integer type before subscripting.

A query result can be the operand of `exists` or `require` with optional
parentheses. For example, `exists from p in Person select p` tests whether
the result sequence is nonempty. Given `id: ref<Person>`,
`require from p in Person where p.id == id select maybe_one p` extracts the
matching row and fails if there is none. Ordinary pipeline evaluation applies.

`and` and `or` short-circuit from left to right. Both statement-form
and expression-form `if` accept any expression of Boolean type as the
condition, including a named type derived from `bool`. The usual effect
rules apply in the enclosing context. For example, given
`flag: optional<bool>`, `if require flag then 1 else 0` tests the
contained Boolean and fails if it is absent. A conditional expression
selects the `then` value when the condition is true and the `else` value
otherwise. Only the selected branch executes. For example, an empty
codespan successor lookup can select the end-of-file branch without failing
on the other branch's `require`. Both branches undergo static checking.

The `then` and `else` branches must have the same type, which is also the
result type of the expression. A concrete type in either branch supplies
the expected type for a literal in the other. The ordinary literal rules
apply, including range checks and adaptation to named types.

When both branches are literals of the same scalar class, the conditional
takes that class’s default type (`i64` for integers, `bool` for Booleans,
and `text` for text). Both literals must fit. Different literal classes
are a type error. If neither branch supplies a concrete type and the
literals have no default (for example, two `none` branches), the
conditional is also a type error.

Determine the result type from the branches before checking the enclosing
assignment, argument or return. For example, `if flag then 0 else 1`
has type `i64`. Consequently, `let n: u8 = if flag then 0 else 1;`
is a type error. Writing `if flag then cast<u8>(0) else 1` supplies a
concrete `u8` branch, so the other literal adapts to `u8`.

For `ticket: u64`, both `if flag then ticket else 0` and
`if flag then 0 else ticket` have type `u64`. With `small: u8`,
`if flag then small else 256` is a static error because 256 exceeds the
range of `u8`. With `signed: i64`, `if flag then signed else ticket` is
a static error because the two concrete types differ.

## Tables, identity and constraints

The host may create multiple instances of one schema. `identity id` opts a
table into store-generated identity under the chosen name. Each table may
have at most one identity member. Only such a table may be the target of
`ref<Table>`. Identity is immutable and unique forever in that table and
store, including after removal. The store supplies the identity on insertion.
Exhaustion of fresh identities may terminate execution.

For every table, `insert` creates a fresh stored row from data fields.
A whole-row `select` or `take` produces a value of the table’s row type.
That value can be copied, passed to another operation, or reinserted,
individually or in a sequence.

For example, given the identity-free declaration `table Label { name: text }`,
`insert Label { name = "blue" };` creates a row. Both
`let x = Label({ name = "blue" });` and `let x: Label = { name = "blue" };`
are static errors. Table types have no standalone field constructor.
An ordinary record type can hold prepared fields for a later insert.

Given `type Reviewer = Person;` and an existing `p: Person`,
`Reviewer(p)` produces a `Reviewer` with the same row fields and origin
identity, if present. This is a value copy. It allocates no row or identity.
A field initializer cannot supply the `Person` argument, including for an
identity-free table. `Reviewer` names a value type. The table is still
`Person`, and direct whole-row reinsertion into it requires a `Person`.

An ordinary numeric ID field such as Ninja's `Job.id` has its declared
integer operations. Its name alone creates neither a generated identity nor
a reference constraint. A typed reference supplied by the host must come
from the receiving store, including references nested in typed arguments.
Opaque internals are uninspected. A foreign-store reference is an error.
A stale same-store reference can still be compared. A lookup by that
identity misses after deletion.

### Table field storage

To check whether a table field can be stored, follow named types to their
definitions, including names inside other types. A sequence anywhere in the
field's declared structure makes it ineligible. For example, given
`type Scores = seq<i64>;` and `type MaybeScore = optional<i64>;`, a table
can store a `MaybeScore`. A field of type `Scores`, or a record containing
a `Scores` field, is a static error. All three types can be query results.
Storage eligibility leaves nominal typing and argument checking unchanged.

A reference is eligible as an entire field of type `ref<T>` or
`optional<ref<T>>`, including named forms of those shapes. A record
containing a reference is ineligible as a stored field. Checking a
reference stops at the handle; it does not traverse the target table.
An opaque value is likewise a leaf: the check examines only the
Schemaforge type. At each successful edit boundary every stored required
reference and every present optional reference must resolve.

Navigating a reference reads the target in
the current store state. An absent optional or missing target fails.

Removal clears surviving optional references to the removed rows in the
same edit. A surviving required reference that would become dangling fails
the edit. Rows removed together can reference each other. Copies outside
the store retain their reference values and can become stale.

A field may appear more than once in a single unique constraint.
For example, `unique (x, x)` has the same effect as `unique (x)`.
The same equality and, for an optional field, the same presence evidence
cover every occurrence when proving a query matches at most one row.

A stored field may appear in a `unique` constraint exactly when its type
defines `==` and `!=`. Each field listed in a composite key must meet
this requirement. Two participating rows conflict when the corresponding
values of **every** listed field compare equal. Check presence at the
outermost level of each listed optional field. If any is absent, the row
skips that constraint. Otherwise compare each complete field value using
ordinary equality. Constraint checks apply to the resulting edit state,
including rows changed together.

For example, suppose `unique (address)` names a field of type
`Address`, with a `text` street and an `optional<text>` unit. Two rows
with `{ street = "Main", unit = none }` conflict because their addresses
compare equal. If the field is instead `optional<Address>`, multiple rows may
have `address = none`. Two present copies of the same address still
conflict. Likewise, for a field of type `optional<optional<text>>`,
`some(none)` is present and conflicts with another `some(none)`.

For a named key type, follow its definitions to determine presence and
compare values of that declared type using the underlying equality rules.
With `type MaybeAddress = optional<Address>;`, any number of rows may
hold `MaybeAddress(none)` in a unique field. Two rows holding
`MaybeAddress(some(a))` and `MaybeAddress(some(b))` conflict exactly
when `a == b`. Ordinary nominal typing still applies to assignments,
arguments and comparison operands.

For example, given `type Square = { x: i64, y: i64 };` and
`type Location = { zone: i64, square: Square };`, a table can declare
`unique (location)` on a field of type `Location`. Two locations conflict
when their zones and both coordinates match. A reference field similarly
uses reference equality. An opaque field, or a record containing one,
lacks equality and is ineligible. The ordinary field storage rules still
apply to every declaration.

## Queries

A query evaluates when reached. It sees the current private state of an
enclosing proc. The resulting value reflects that evaluation across later
edits. A pipeline has one source, a table or an expression producing a
sequence. Nested queries can correlate with outer bindings.

A named query declares its return type with `-> T`. Its body is a
`select` expression. Type the projection, apply the selector’s cardinality
rule, and check that the resulting type matches `T`. For example, given
`xs: seq<i64>`, `from x in xs select first x` matches a declaration of
`-> optional<i64>`. Declaring `-> i64` for that body is a type error.

### Pipeline evaluation

Each clause processes the complete logical result of the preceding clause.

1. `from` supplies all rows of the source table in the query's state, or
   evaluates a sequence source once and supplies all its occurrences.
2. `where`, when present, tests its predicate for each input occurrence.
   Only occurrences for which the predicate is true reach the next stage.
3. `order by`, when present, evaluates the declared sort keys for every
   surviving occurrence and orders the stream by those keys.
4. `limit`, when present, evaluates its count once and takes the corresponding
   prefix of that stream.
5. The terminal verb consumes the resulting stream. For `select`, the
   selector determines which projections to evaluate. For `take` or a bulk
   insert, the resulting rows determine the edit. Update and delete use
   the same selection rules.

If a stage fails, that failure ends the pipeline. A later limit, selector
or consumer cannot suppress it. Short-circuiting within a predicate still
applies. An implementation may fuse stages or avoid materializing rows
when it preserves the permitted results, failures and edits.

For a sequence parameter `xs: seq<i64>` containing `[2, 0]`:

| Expression | Outcome |
| --- | --- |
| `from n in xs where 10 / n > 1 limit 1 select n` | Fails on the second predicate, even though the first row passes. |
| `from n in xs order by 10 / n limit 0 select n` | Fails computing the sort key for zero. |
| `from n in xs where n != 0 order by 10 / n select n` | Returns `[2]`. The zero never reaches the sort. |
| `from n in xs limit 0 select 10 / n` | Returns an empty sequence. The projection has no input. |
| `from n in xs select first 10 / n` | Returns `some(5)`. Only the first occurrence is projected. |
| `count(from n in xs select 10 / n)` | Fails evaluating the inner projection before the count. |

### Ordering and cardinality

`where` filters rows. A table's scan order is unspecified. For a sequence,
filtering and projection preserve its order. `order by` establishes a new
order. A single key defaults to ascending. With multiple keys every direction
must be explicit. Ties can occur in either order, including for a sequence
source. The [Ninja example](../examples/ninja.sf) uses descending priority
and then its ordinary integer job ID to choose a particular winner.

`limit` counts rows before the final selector or projection. Its expression
is evaluated once in query state and can use enclosing bindings, but cannot
use the current row. Integer literals and built-in integer types are valid
counts. Named integers require a cast. Zero selects no rows. A count larger
than the remaining stream selects all of it. A negative count fails.
Without an explicit order an unordered table limit can select different
subsets. A sequence limit preserves its prefix.

| Selector | Required evidence | Empty selection | Successful result |
| --- | --- | --- | --- |
| Unqualified | None | Empty sequence | `seq<T>` |
| `maybe_one` | Static at-most-one bound | Absent | `optional<T>` |
| `just_one` | Static at-most-one bound | Failure | `T` |
| `at_least_one` | None | Failure | Nonempty `seq<T>` |
| `first`, `last` | Ordered input | Absent | `optional<T>` |

A complete fixed unique key or generated identity proves an at-most-one
bound. Equality must fix the row's key to a value independent of that row.
For example, `f.path == path` fixes a unique path, whereas
`f.path == f.path` does not. Optional key components must be known
present at the same outer level used by the constraint. For the required
unique `address` above, `where p.address == wanted` with `wanted: Address`
fixes the complete key even when `wanted.unit` is absent. For a directly
optional key field, equality alone to a possibly absent parameter is
insufficient.

For this proof, collect the predicate’s outer `and` terms, descending
through parentheses and nested `and`s. An equality can be the entire
predicate. Every component of one key must be fixed by these terms.
An `or` term can further filter the rows, but equalities inside its
branches supply no key evidence.

Suppose `email: optional<text>` is a unique field of `Person`. The lookup
`where p.email == some(address)` fixes a present key for `address: text`.
For `wanted: optional<text>`, the following also proves at most one row:

```text
from p in Person
where (exists p.email) and p.email == wanted
select maybe_one p
```

The explicit `exists` test on the same key field establishes presence for
every matching row. When `wanted` is absent, the query returns `none`,
even if many people have no email. Either order of the two conjuncts
supplies the proof. Evaluation still short-circuits from left to right.
The same proof applies to a named optional. For a unique field
`address: MaybeAddress` and a parameter `wanted: MaybeAddress`,
`(exists p.address) and p.address == wanted` fixes a present key.

For example, if `p.id` is unique, `p.id == id and (p.active or p.pending)`
proves at most one row. The predicate
`(p.id == id and p.active) or (p.id == id and p.pending)` is a legal
filter. With that predicate alone, `maybe_one` and `just_one` are static
errors. The check uses the predicate as written, before optimization.

A `limit` whose literal-only integer expression evaluates to 0 or 1
establishes the same bound for `select`, `take`, `update` and `delete`.
Use the ordinary [literal evaluation rules](#literals-construction-and-conversions).
For example, `limit (2 - 1)` proves at most one row even without an
`order by`. A larger limit or a runtime parameter supplies no bound of one
on its own. Failure to establish a required bound is a static error.

With `limit (1 - 1)`, the selector receives zero rows if earlier stages
succeed. Thus `select maybe_one` yields `none` and `select just_one`
fails at runtime. A sequence source supplies the order needed for
`first` or `last`. A table source needs an explicit order.

Ordinary `select` evaluates the projection for each row in its selected
stream, including when the resulting sequence is only counted or tested
for nonemptiness. A row beyond the limit contributes no projection.
`first` and `last` choose one row and then evaluate only its projection.
Either tied winner is permitted. On an empty stream neither selector
evaluates its projection.

## Procedures and edits

A top-level call is atomic. Statements execute in source order. Each edit
reads its own starting state, computes its changes together and checks
constraints immediately afterward. Later statements and nested calls see
the edited state. Only successful completion of the top-level call publishes
the changes. A failure, including a nested failure after a successful edit,
restores the whole store to its pre-call state. Schemaforge does not undo
external host actions on the resource behind a copied handle.

A mutable context admits both read-only and mutating expressions. In an
immutable context every subexpression must be read-only. This is checked
even for branches and operands that runtime evaluation may skip.

| Context | Rules for effects |
| --- | --- |
| Query body and named query arguments | Immutable, including a query invoked inside a proc |
| Edit inputs, including selection clauses, insert operands and update assignments | Immutable. Compute inputs against the edit's starting state. |
| Proc initializers, returns, proc call arguments, statement `if` conditions and `assert` conditions | May use a value-producing insert, a take, or a call to a value-returning proc. |
| Proc call as a statement | May call any proc. On success, the caller discards any returned value and continues with the callee’s edits visible. Failure propagates and rolls back the top-level call. |

A call to a value-returning proc yields its declared result type. The call
requires a mutable context even if the callee only reads the store. For
example, a proc can bind `let copy = duplicate(id);` and then pass `copy`
to a named query. Calling `duplicate(id)` inside that query’s argument
would be a static error. The same restriction applies to query predicates,
projections and edit inputs. An expression-form `if` passes its enclosing
context to its condition and both branches.

For example, suppose `try_reserve(id)` is a proc returning `bool`. In a
proc body, `if try_reserve(id) { … }` runs the call before choosing the
branch. Any edits it made remain visible even when it returns false.
`assert try_reserve(id);` also runs the call, but a false result rolls back
the entire top-level call, including those edits. A read-only query may
supply either condition. Using `where try_reserve(id)` in a query is a
static error.

Arguments are evaluated before the call. An expression's effects precede its
result. Sibling evaluation order is unspecified except where an operator
imposes order. `assert condition;` runs in every build. A false condition
aborts the call. Failure while evaluating the condition reports that
underlying check.

In a proc declared `-> T`, every successful path must explicitly return
a value. Each `return expr;` checks the expression against the declared
type `T` under the ordinary typing rules. For example, `return none;` is
valid for `-> optional<i64>`, while a bare `return;` is a static error.
In a proc without a declared return type, the only valid return statement
is `return;`. Such a proc may also finish at its closing brace. An early
return ends the current proc.

**Return coverage.** A value-returning proc is valid only if its body
guarantees a return by the following structural rules.

- A `return` statement guarantees a return.
- An `if` statement guarantees a return when it has an `else` and both
  branch blocks guarantee a return. All other statements can fall through.
- A block guarantees a return when it contains a statement that guarantees
  a return. Any statements after that point still undergo static checking.

For example, `if flag { return 1; } return 2;` covers both paths, as does
`if flag { return 1; } else { return 2; }`. Two successive statements
`if flag { return 1; } if not flag { return 2; }` leave the closing brace
reachable under this check. The rule uses statement structure alone, even
for literal conditions or calls that always fail.

**Recursive calls.** Queries and procedures may call themselves directly
or participate in a cycle of calls. Each call must satisfy the ordinary
type and effect rules. A query remains read-only through the entire call
chain. Recursive procedure calls share the top-level call's private store
state. If a nested invocation reports an ordinary error, all edits made by
the top-level call roll back, including edits made before entering recursion.

Termination is the schema author's responsibility. V1 provides no portable
recursion limit or guarantee of tail-call optimization. Stack exhaustion
follows the host runtime's behavior.

**Insert.** `insert T { … }` supplies the complete data fields for one new row.
A statement needs no identity on the destination. A value-producing insert
requires an identity-bearing table and yields `ref<T>`. For bulk insertion,
`insert T from x in source values { … };` forms a single edit. A pipeline
ending in `insert T { … }` yields `seq<ref<T>>` in input order when used as a
value. Empty input inserts nothing. A single-row insert also accepts a whole-row value of the
destination table's type. For example, `insert Person p` inserts a new row
using the data fields of `p`. If the table declares an identity, the store
generates a fresh one. The input value retains its original identity. A
row obtained by `select` can still be live; a row removed by `take` keeps
its former, now stale, identity. Reinsertion never makes that identity live
again. For an identity-free table the statement `insert T row;` inserts
the data and has no result.

Given `rows: seq<T>`, `insert T rows;` reinserts the sequence in one
atomic edit. Each occurrence contributes its data fields once, including
repeated occurrences of the same source row. For an identity-bearing table,
each new row gets a distinct fresh identity. In value position the result
is a `seq<ref<T>>` in input order. An empty sequence inserts nothing and
yields an empty result in value position. A constraint failure anywhere in
the batch rolls back the entire top-level call.

Ordinary fields, including unique keys and references, copy as values. A
reference pointing to the source row still designates that row. Inserting
a live row that conflicts with a unique key, or attempting to store a stale
reference from a taken row, fails under the usual edit and rollback rules.
See the [reinsertion example](GRAMMAR.md#reinserting-a-row).

**Update.** `update` changes selected rows together. All assignment
right-hand sides read the pre-edit values, so two fields can be swapped.
Assigning the same field twice in a `set` clause is a compile-time error.
The grammar's small program swaps two occupied squares without an
intermediate uniqueness failure.

**Delete and take.** `delete` removes rows. `take` removes exactly the rows
it returns and yields their pre-edit values. Both target stored table rows.
To remove rows identified by a sequence, filter the table by membership.
Duplicate references select the same table row only once. A taken identity
is stale after the edit.

Update, delete and take accept filters, ordering and limits. The three
cardinality qualifiers count selected rows, including those whose assigned
values happen to be unchanged. They use the same proofs and empty-stream
rules as selection. Update and delete are resultless statements. Take's
result shape follows the selector table with the table row type as `T`.

## Host results and failures

Every generated query and proc returns a success-or-failure result. Its
signature is independent of whether its current body can fail. Rust uses
`Result` and C++ uses an equivalent value result. A resultless proc has an
empty success value. A lookup can succeed with absence.

Every query returns a value. A returned payload can survive later edits,
pin release and store destruction. In the [LevelDB case](case-studies/leveldb.md),
a lookup through a released pin misses and a previously returned payload
handle remains usable. A host that wants cleanup at a particular step must
release all its owning handles at that step.

An ordinary error contains only its built-in diagnostic. Callers retain
inputs needed for retry. The diagnostic identifies the failing check and
its source location when it originates in schema code. A constraint
failure also identifies the table and constraint. Conflicting values are
omitted. The first failure in a permitted evaluation order is reported.
An insert that violates two unique keys may report either.

| Operation | Observable cause |
| --- | --- |
| Integer arithmetic or count | Zero divisor or an unrepresentable result, as applicable |
| Numeric cast | Value outside the destination range |
| Sequence subscript or limit | Invalid index or negative limit, respectively |
| `require` | Absent optional |
| `just_one` or `at_least_one` | Required selection empty |
| `assert` | Condition evaluated to false |
| Edit that violates a constraint | Affected uniqueness or stored-reference integrity check |
| Reference navigation | Absent reference or missing target |
| Host reference argument | Originates in a different store |

Allocation, stack exhaustion and host resource cleanup failures follow the binding and
runtime. Any failure exposed as an ordinary Schemaforge error must honor
the whole-call rollback and diagnostic contract. In particular, wrong-store
input fails even when its numeric representation happens to match a live
row in the receiving store.

## Worked example

The registry stores a caller-supplied ID, a unique path and a copiable
parser-state handle. Both uniqueness constraints apply on registration.
Renaming the file preserves its ID and payload.

```text
dialect 1;
schema file_registry;
opaque Payload;

table File {
  id: i64,
  path: text,
  state: Payload,
  unique (id),
  unique (path),
}

proc register(id: i64, path: text, state: Payload) {
  insert File { id = id, path = path, state = state };
}

query find_id(path: text) -> optional<i64> {
  from file in File
  where file.path == path
  select maybe_one file.id
}

query path_of(id: i64) -> optional<text> {
  from file in File
  where file.id == id
  select maybe_one file.path
}

proc rename(id: i64, new_path: text) {
  update just_one File as file
    where file.id == id
    set path = new_path;
}

query read_state(id: i64) -> optional<Payload> {
  from file in File
  where file.id == id
  select maybe_one file.state
}
```

Register file 7 at `a` with payload A and file 9 at `b` with payload B.
Starting each case from that state gives the following observations.

| Call | Result and subsequent state |
| --- | --- |
| Rename 7 to `c` | Success. The lookup by `a` misses, `c` resolves to 7, and reading 7 yields A. |
| Rename 7 to `a` | Success. The original bindings still resolve. |
| Rename 7 to `b` | Duplicate-path diagnostic. Both original bindings and payloads survive. |
| Rename missing file 8 to `c` | Required-selection diagnostic. Both originals survive. |
| Register 7 at `b` | Either unique constraint can be reported. Both originals survive. |

The [case-study index](case-studies/README.md) links ten larger workloads
and their expected observations.
