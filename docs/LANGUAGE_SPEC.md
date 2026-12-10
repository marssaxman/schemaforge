# Schemaforge v1 language specification

Schema source files must be valid UTF-8. A schema declares types, tables and operations. A host creates a **store**
from the schema and calls its queries and procedures. Each store has its own
tables and identities. A query reads the store. A procedure (`proc`) can
change it. The result of a call, its diagnostic on failure and the store state
visible to subsequent calls form the observable contract.

This is the v1 draft. The [grammar](GRAMMAR.md) defines source syntax.

## Dialect header

Every source file must begin with a dialect header, followed by its schema
declaration. [Whitespace and comments](GRAMMAR.md#tokens) may precede the
header. In v1 the header is `dialect 1;`. Its number selects the language
rules for the entire file. A missing header is a source error. An
unsupported dialect is a source error whose diagnostic identifies the
requested and supported dialects. After the header, `dialect` is an
ordinary identifier.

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
`count`. In pipeline terminal position, `count` denotes the terminal.

A parameter, `let` binding or row alias must have a different name from
every declaration and predeclared name in its schema. It must also be
distinct from value bindings in the same or an enclosing scope. For
example, `let count = count(xs);` is a name-resolution error because
`count` names a built-in. With `let total = count(xs);`, the call names
the built-in and `total` names its result.

A `let` binding is immutable and becomes visible after its initializer.
A type annotation checks the resolved initializer, adapting literals as
needed. A row binding qualifies field reads, as in `file.path`. See
[Pipeline sources and aliases](#pipeline-sources-and-aliases) for its scope.

Procedure blocks resolve statements in source order. Parameters are visible
throughout their procedure or query body. Each statement-form `if` branch
has its own scope, enclosing the bindings visible at the `if` statement.
Branch bindings do not escape their block, so sibling branches may reuse
a name. A `let` cannot reuse a visible binding in its own or an enclosing
scope. A later `let` is not yet visible when an earlier statement or
nested block is resolved. [Expression bodies](#expression-bodies) follow
the same rules for their bindings.

For example, the two branch bindings below are valid, as is the later
outer binding. Moving the outer `let n = 3;` before the `if` makes the
branch declarations invalid because `n` would already be visible.

```text
if flag {
  let n = 1;
} else {
  let n = 2;
}
let n = 3;
```

In `update` and `delete`, a target of the form `p in Person` binds the
current row to `p`, which is visible in `where`, `order by` and `set`.
The target after `in` must name a table. A bare table name leaves the
current row unbound. Bare names in expressions follow ordinary lexical
scope, and `limit` uses the enclosing scope even when the edit binds a row.

In `set field = expr` and `insert T { field = expr }`, each field label
names a data field of the destination table. For a proc parameter
`active: bool`, `update Person set active = active;` sets the field on
every row to the parameter value. To delete rows by their stored value,
write `delete p in Person where p.active;`. With the same parameter,
`delete Person where active;` deletes all rows when the parameter is true
and none when it is false.

For a table `Stats` with a `count: u64` field and a sequence parameter
`xs`, both `insert Stats { count = count(xs) };` and
`update Stats set count = count(xs);` write the sequence length to that
field. Reading its stored value in an update requires a row binding, as in
`update s in Stats set count = s.count + 1;`.

The entire program is checked, including unused declarations, unreachable
branches and operands skipped at runtime. An unused binding is valid.
Static checks include name resolution, types, and
[literal folding and reification](#literal-folding-and-reification).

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

For scalar operators, a compatible literal operand adapts to the other
operand's concrete type, including a named type. Concrete operands must
have the same type. Unary and binary operations that produce a value of
the operand's scalar type retain that type; comparisons produce `bool`.
For example, given `type Enabled = bool; type Path = text;` and
`type Offset = i64;`, with `flag: Enabled`, `path: Path` and
`offset: Offset`, both `flag and false` and `not flag` have type `Enabled`.
`path < "z"` has type `bool`, and `-offset` has type `Offset`, subject to
the underlying integer range check. A Boolean-derived value can be used
as a condition regardless of its name.

For an operation on a composite or reference, follow the operand's type
definitions to find its shape and apply the rules for that shape. This
also works through multiple named definitions. A field or element read
returns the exact declared field or element type, including any name it
has. For binary equality, both operands must have the same type after
literal adaptation, and that type must support equality. A named sequence
and its underlying sequence remain distinct types for equality, assignment,
argument passing and returns.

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
to records, optionals, sequences and rows. The binding defines how opaque
values are copied and how any resources they carry are managed.

### Value type definitions

Value type definitions must be acyclic. Follow defining type names, record
fields, table row data fields, optional elements and sequence elements.
Reaching the type being defined again is a compile-time error, including
in an unused declaration. This rule applies even if a particular value
could use `none` or `[]` to end the nesting.

| Declarations | Result |
| --- | --- |
| `type A = B; type B = i64;` | Valid forward reference. |
| `type A = B; type B = A;` | Invalid cycle through names. |
| `type Tree = { children: seq<Tree> };` | Invalid cycle through a field and its sequence element. |
| `type A = { b: optional<B> }; type B = { a: A };` | Invalid mutual containment. |
| `table Node { child: optional<Node> }` | Invalid cycle through a row data field and its optional element. |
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

The decimal digits of an integer literal must fit in `u64`. During literal
evaluation, integer values have a sign and a magnitude that fits in `u64`.
Unary minus is a separate operation and produces a signed value before type
resolution. Each literal arithmetic operation must produce a magnitude
that fits in `u64`; an out-of-range intermediate result fails the literal
value check even if a later operation would bring it back into range. This
representation is used by the compiler during literal evaluation. The
result must fit its concrete destination type when adapted.

For example, `-18446744073709551615` is representable during literal
evaluation, although it does not fit any built-in integer type. The
expression `(18446744073709551615 + 1) - 1` fails at the addition.

Sequence subscripts and `limit` counts accept built-in integers and any
named type whose definitions lead to a built-in integer type. Both
operations use the operand's mathematical value, including its sign.
Ordinary nominal typing still applies to assignments and comparisons.

### Literals, construction and conversions

Resolve expressions depth-first. A literal can resolve to a form that
retains its value or its already-resolved children until it is adapted
to a concrete type. A typed boundary, such as an annotated local,
parameter, operation result or field assignment, checks the resolved
expression. It can adapt a literal, including its literal children, to
the destination type. Operators and queries resolve their own operands
and determine their results using local information.

Integer, Boolean and text literals adapt to a compatible expected type,
including a named type. Their defaults are `i64`, `bool` and `text`,
respectively. A concrete integer operand provides the type for its literal
counterpart. A literal that cannot fit that type is a source error.
[Literal folding](#literal-folding-and-reification) can compute a literal
result before adaptation. For example, `let n: i8 = (127 + 1) - 1;`
succeeds. A scalar comparison of literal values yields a Boolean literal
result.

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

A record initializer resolves each field expression and retains the
field names for adaptation to a concrete record type. At adaptation,
check that every field appears exactly once, including optional fields,
and check each resolved field expression against its declared type.
Fields match by name. Their values are evaluated in written order. A record
initializer has no default type.

A named record constructor takes one argument of its immediately defining
type. A field initializer supplies that argument in `Point({ x = 2, y = 3 })`.
Given `type ScreenPoint = Point;` and `p: Point`, `ScreenPoint(p)` produces
a `ScreenPoint` with the same field values. A value of a separately named
record type with identical fields fails the argument type check.
A query projection that needs record type context must supply it, for
example by using the constructor.

`some(x)` constructs a present optional. There is no implicit wrapping
or flattening. An optional projection under `maybe_one` distinguishes no
matching row from a matching row with an absent field.

At a typed boundary, `none` adapts to an optional, `some(x)` checks its
resolved payload against the optional's element type, and a sequence
literal checks each resolved element against the sequence's element type.
These rules also apply to named forms of those types. A concrete child
must already have the exact required type. For example,
`let xs: seq<u8> = [1 + 2];` succeeds because `1 + 2` resolves to a
literal, while `let xs: seq<u8> = [if flag then 1 else 2];` fails because
the conditional resolves to `i64`.

When a concrete type is needed locally, use the resolved expressions that
must share a type. A concrete type supplies the target for compatible
literals, and all concrete types at that position must agree. With only
literals, combine their shapes recursively before applying scalar
defaults. `some` supplies an optional's payload shape and `none` leaves
it open. Nonempty sequences contribute their element shapes and `[]`
leaves the element open. Each partial shape can use information from
its siblings regardless of order. A record initializer needs a concrete
record type. A remaining unknown type or incompatible shapes produce a
type error. Inferred optional and sequence shapes use the built-in type
constructors, and concrete element types retain their names.

Apply this rule to sequence elements, equality operands and conditional
branches. For membership, match the left operand with the element type
of the right operand, combining it with the element shapes of a literal
sequence before choosing defaults. Membership uses equality at that
element type and produces `bool`. Empty sequences yield false and
duplicate matches do not change the answer. Use `not (x in xs)` for
negation. Two cases need no element type. `exists none` is false, and
`none == none` is true.

| Expression or binding | Resolution |
| --- | --- |
| `some(4) == none` | Compare `optional<i64>` values. |
| `1 in []`, `1 in [1, 2]` | Use `i64` as the element type. The results are false and true, respectively. |
| `byte in [1, 2]` given `byte: u8` | Adapt the sequence elements to `u8`. |
| `let xs = [some(1), none];` | Infer `seq<optional<i64>>`. |
| `let xs = [[], [1, 2]];` | Infer `seq<seq<i64>>`. |
| `let value = some(4);` | Infer `optional<i64>`. |
| `let value = none;`, `let xs = [];`, `let xs = [none];` | Static errors because the element type is undetermined. |
| `let value: optional<u8> = none;`, `let xs: seq<u8> = [];` | Adapt to the annotated types. |
| `[] == []`, `none in []` | Static errors because the element type is undetermined. |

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

An integer literal operand supplies its evaluated value directly to the
cast, without first defaulting to `i64`. Thus
`cast<u64>(9223372036854775808)` succeeds when evaluated. The destination
range check runs when the cast runs, including for a literal operand.

For example, given `type Offset = i64;` and `type Slot = u8;`,
`cast<Slot>(offset)` converts an `Offset` parameter with value 255 to a
`Slot` with value 255. Values −1 and 256 fail at runtime. The same check
applies to a literal source, so `cast<u8>(256)` fails if evaluated.
Concrete integer values still require an explicit cast between distinct types.

### Literal folding and reification

During depth-first resolution, **literal folding** evaluates scalar
arithmetic, comparison and Boolean operators whose operands all have
preliminary literal types. These operations produce literal results.
Also fold `in` when the left operand and all elements of a sequence literal
are literals after resolution, using the usual membership typing rules.
Fold `exists none` and `none == none` to Boolean literals.

**Reification** gives a resolved literal a concrete type. Use the local
typing and adaptation rules to choose the type and check that the literal
fits it, including any literal children. Folding and reification can
interleave during resolution. For example, in `let n: u8 = (255 + 1) - 1;`,
the arithmetic folds in the preliminary integer type and the result `255`
fits `u8`. In `let n: u8 = 255 + 1;`, the folded result `256` fails
reification to `u8`.

Resolve every subexpression, including both operands of `and` and `or`,
both branches of `if`, and initializers in unreachable code. Every
required literal fold and reification must succeed. A failure is a source
error even in a subtree that runtime evaluation always skips. An `if`
expression resolves both branches to a common concrete type regardless
of the condition's value.

| Expression | Source error |
| --- | --- |
| `false and (1 / 0 == 0)` | Literal division by zero in the right operand. |
| `if true then 7 else 1 / 0` | Literal division by zero in the `else` branch. |
| `if true then cast<u8>(0) else 256` | The literal `256` cannot be reified as `u8`. |
| `if true then none else some(1 / 0)` | Literal division by zero in the optional payload. |

An operation with concrete operands follows the rules for those types.
A binding has a concrete type even when its initializer is a literal.
An explicit cast produces a concrete type. Integer casts, subscripts and
limits can consume the evaluated value of an integer literal directly,
as described in their respective rules.

Checked operations on concrete types run their value checks when
evaluated. For example, `cast<u8>(255) + 1` overflows at runtime, and
with `n: i64`, `n / (2 - 2)` evaluates the literal divisor to zero during
type resolution and fails if the division runs. A `limit` checks its
count when the pipeline reaches it, including `limit -1`. A subscript
likewise checks its bounds when it runs. For example, with
`type Batch = { items: seq<i64> };`, `Batch({ items = [10, 20] }).items[5]`
fails at runtime if evaluated.

Runtime short-circuiting still applies to concrete operations. For
example, `false and (cast<i64>(1) / 0 == 0)` evaluates to `false` because
the concrete division is skipped. The following conditional also succeeds:

```text
let denominator = 0;
let value = if denominator == 0 then 9 else 1 / denominator;
```

### Constant folding

After type resolution, **constant folding** is an optional optimization
of concretely typed expressions. Known values retain their concrete types
during optimization. Constant folding preserves source acceptance, static
diagnostics, expression types, effects, short-circuiting and observable
failures. A known failure in a concrete operation retains its runtime
semantics.

### Presence, sequences and control flow

`exists` tests optional presence, sequence nonemptiness or reference liveness,
according to the operand's shape, and returns `bool`. On an optional
reference it tests presence, even if the reference is stale. `require`
extracts an optional's element with its declared type and fails on absence.
`count(xs)` returns the number of occurrences as a checked `u64`. A
subscript returns an element with its declared type. Its index must be an
integer literal or have a [built-in or named integer type](#built-in-integers).
The index is zero-based and checked against both bounds at runtime.

Given `type Offset = i64; type Position = Offset;`, `xs[pos]` accepts
`pos: Position` directly. A negative position or one at or beyond the
sequence length fails when the subscript runs.

An integer literal index supplies its evaluated value directly, without
first defaulting to `i64`. For example, `xs[9223372036854775808]` is
checked against the sequence bounds at runtime. A negative literal index
also fails the runtime bounds check.

Given `type Scores = seq<i64>;` and `scores: Scores`, `count(scores)` has
type `u64`, `scores[0]` has type `i64`, `1 in scores` has type `bool`, and
`from x in scores select x` has type `seq<i64>`. The alias `x` has type
`i64`. Given `type MaybeScores = optional<Scores>;` and `m: MaybeScores`,
`exists m` has type `bool` and `require m` has type `Scores`.

Sequence sources and operands of `count`, subscripting, `exists` and
`require` resolve their types locally. For example, `count([1])` has type
`u64`, while `count([])` and `from x in [] select x` lack an element type.

Prefix `exists` can take a complete pipeline without parentheses. For
example, `exists from p in Person select p` tests whether the result
sequence is nonempty. `require` has unary precedence, so it takes a
parenthesized pipeline or conditional as an operand. Given
`id: ref<Person>`, `require (from p in Person where p.id == id select maybe_one p)`
extracts the matching row and fails if there is none. Ordinary pipeline
evaluation applies.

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

Resolve the `then` and `else` branches to a common concrete type using the
[literal rules](#literals-construction-and-conversions). That type is also
the result type of the expression. For example, `if flag then some(1) else none`
has type `optional<i64>`. With two `none` branches the element type is
undetermined and the expression is a static error.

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

### Expression bodies

A query body and a parenthesized expression share the same structure.
Each contains zero or more `let` bindings followed by one result
expression. Each binding has a semicolon. The result expression ends at
the closing brace or parenthesis. Ordinary grouping `(expr)` is the case
with no bindings.

An expression body introduces a local scope. Resolve its bindings in
source order, then resolve the result expression. At runtime, evaluate
the initializers in that same order before evaluating the result. Each
binding becomes visible after its initializer and stays inside the body.
The usual [name and shadowing rules](#names-and-scope) apply.

The body's result has the resolved type or literal form of its final
expression. For example, `let small: u8 = (let n = 100; 1);` adapts the
result literal `1` to `u8`. The unannotated binding `n` has type `i64`.
When evaluation reaches a body, its initializers run before it yields
the result, even if that result was folded during resolution.

A query body is read-only. A parenthesized body inherits the effect
context where it appears. The context applies to each initializer and
the result expression. A runtime conditional can skip the whole body,
but all of it is checked statically. For example,
`if false then (let unused = 1 / 0; 7) else 9` is a source error under
the [literal folding rules](#literal-folding-and-reification).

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
An ordinary record type can hold prepared fields for a later insert,
which supplies them through a field initializer.

Given `type Reviewer = Person;` and an existing `p: Person`,
`Reviewer(p)` produces a `Reviewer` with the same row fields and origin
identity, if present. This is a value copy. It allocates no row or identity.
A field initializer cannot supply the `Person` argument, including for an
identity-free table. `Reviewer` names a value type. The table is still
`Person`, and direct whole-row reinsertion into it requires a `Person`.

Field access on a record or row reads the field from the value. Given
`type Card = { name: text }; type Profile = Card;` and `card: Profile`,
`card.name` has type `text`. Given `r: Reviewer`, `r.name` reads the
captured name and has the type declared on `Person`. For an identity-bearing
`Person`, `r.id` returns the captured identity of type `ref<Person>`,
even after the original row has been removed.

An ordinary numeric ID field such as Ninja's `Job.id` has its declared
integer operations. Its name alone creates neither a generated identity nor
a reference constraint. A stale same-store reference can still be
compared. A lookup by that identity misses after deletion.

The [host argument rules](#host-arguments) exempt a whole row's origin
identity from the check against the receiving store. That identity still
belongs to its source store and can resolve only there.
An extracted origin reference retains its source store. It compares
unequal to references from other stores, is not live in the receiving
store, and navigation there fails with a missing-target diagnostic. It
can be passed to nested DSL calls or returned to the host. Storing it in
the receiving store fails the stored-reference integrity check.

For example, suppose `Person` has a generated identity and a single data
field `name: text`. The host can pass a `Person` row from store A to a
proc in store B. If the proc executes `insert Person p`, B issues a fresh
identity for the new row. If the input row also contains a `team: ref<Team>`
field pointing to a team in A, the ordinary reference check fails before
the proc runs.

### Table field storage

To check whether a table field can be stored, follow named types to their
definitions, including names inside other types. A sequence anywhere in the
field's declared structure makes it ineligible. For example, given
`type Scores = seq<i64>;` and `type MaybeScore = optional<i64>;`, a table
can store a `MaybeScore`. A field of type `Scores`, or a record containing
a `Scores` field, is a static error. All three types can be query results.
Storage eligibility leaves nominal typing and argument checking unchanged.

A table row type is ineligible as a stored field, both directly and inside
a composite. This applies to every table, including identity-free ones,
and to named specializations of row types. For example, given
`type Reviewer = Person;`, both `snapshot: Person` and
`snapshot: optional<Reviewer>` are invalid field declarations.

To store a snapshot, declare a record of the data to keep and initialize
it from the row's fields. Given `table Person { identity id, name: text }`,
the following copies the person's name into an audit row.

```text
type PersonSnapshot = { name: text };
table Audit { snapshot: PersonSnapshot }

proc log_person(p: Person) {
  insert Audit { snapshot = PersonSnapshot({ name = p.name }) };
}
```

The snapshot carries only the fields declared by its record type.

A reference is eligible as an entire field of type `ref<T>` or
`optional<ref<T>>`, including named forms of those shapes. A record
containing a reference is ineligible as a stored field. Checking a
reference stops at the handle; it does not traverse the target table.
An opaque value is likewise a leaf: the check examines only the
Schemaforge type. At each successful edit boundary every stored required
reference and every present optional reference must resolve.

Navigating a reference reads the target in the current store state and
returns the field's declared type. Given `type Owner = ref<Person>;`
and `owner: Owner`, `exists owner` tests liveness and `owner.name` reads
the live row's name. Navigation fails if the target is missing.

An optional payload must be extracted before accessing its fields. This
applies to named optionals and to optionals that hold references. Given
`type MaybeOwner = optional<Owner>;` and `m: MaybeOwner`, `m.name` is a
static type error. Write `(require m).name` to extract an `Owner` and
read `Person.name`. If `m` is absent, `require` fails with an absent-optional
diagnostic. If `m` holds a stale reference, extraction succeeds and field
access fails with a missing-target diagnostic. `exists m` tests presence
and is true in the stale-reference case.

The [edit evaluation rules](#edit-evaluation) specify when removal clears
optional reference fields and when a surviving required reference causes
an edit to fail. Copies outside the store retain their reference values
and can become stale.

A field may appear more than once in a single unique constraint.
For example, `unique (x, x)` has the same effect as `unique (x)`.
Two `unique` declarations in the same table are equivalent when they name
the same set of fields, regardless of order or repetition. Declaring both
`unique (x)` and `unique (x, x)`, or both `unique (x, y)` and `unique (y, x)`,
is a static error.

A `unique` clause may name only declared data fields of its table whose
types define `==` and `!=`. A generated identity is already unique and
listing it in a `unique` clause is a static error. Two participating rows
conflict when the corresponding values of **every** listed field compare
equal. Check presence at the outermost level of each listed optional
field. If any is absent, the row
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

A query evaluates when reached. A named query runs after its arguments
have been evaluated and sees the current private state of an enclosing
proc at that point. The resulting value reflects that evaluation across
later edits. See [call evaluation](#procedures-and-edits).

Pipelines ending in `select`, `exists` or `count` are read-only in every
context. Their source expression, `where` predicate, `order by` keys,
`limit` count and any projection are immutable. A proc can evaluate a
mutating expression first and pass its result to a pipeline through a binding.
For example, if `make_rows()` returns `seq<i64>` and `next_limit()` returns
`u64`, and both are procs, the following is valid:

```text
let rows = make_rows();
let max_rows = next_limit();
let selected = from n in rows order by n limit max_rows select n;
```

Using `make_rows()` as the source, `next_limit()` as an ordering key or
`next_limit()` as the limit in that select is a static error. This applies
even when the select occurs in a mutable proc context.

A named query declares its return type with `-> T`. Its braces contain an
[expression body](#expression-bodies). The declared return type checks the
resolved result expression and can adapt a literal at that boundary. For
example, `query default_limit() -> u8 { 10 }` returns `10` as a `u8`.
A query may bind a pipeline result and then count the values it selected.

```text
query active_count(states: seq<bool>) -> u64 {
  let active = from state in states where state select state;
  count(active)
}
```

For every `select`, resolve the projection locally, then determine the
complete result type from the
[selector](#ordering-and-cardinality). The declared return type of a named
query or the surrounding use of an inline query checks the complete result
type. Neither supplies type information to the projection. This applies to each
selector, including `just_one`, whose result type is the projection type
itself.

For example, given `xs: seq<i64>`, the body `from x in xs select first x`
has type `optional<i64>`. It fits a named query declaring
`-> optional<i64>` or a local annotated `: optional<i64>`.

In the examples below, `missing: optional<i64>` is an enclosing parameter
and `type Point = { x: i64 };` supplies the record type. Each pipeline can
be the body of a named query declared `-> R` or the initializer of a
local binding `let result: R = …;`.

| Pipeline | Result type `R` | Without local type information |
| --- | --- | --- |
| `from x in xs select cast<u8>(1)` | `seq<u8>` | `select 1` produces `seq<i64>`. |
| `from x in xs select some(1)` | `seq<optional<i64>>` | `select some(none)` lacks a type for the inner optional's element. |
| `from x in xs select maybe_one missing` | `optional<optional<i64>>` | `select maybe_one none` needs a locally determined optional type. |
| `from x in xs select Point({ x = x })` | `seq<Point>` | `select { x = x }` needs a locally determined record type. |

### Pipeline sources and aliases

A `from` pipeline has one source. A bare table name as the source scans
that table in the current store state. A sequence-valued expression
supplies its occurrences. Either source can follow `from` directly. For
example, `from Person count` counts the table rows, and
`from saved_people limit 10 count` counts up to ten occurrences of
`saved_people: seq<Person>`. Parentheses can group a sequence expression,
including a nested pipeline. A table name has no value in expressions, so
`from (Person) count` and `let rows = Person;` are static errors.

The optional `p in` before the source introduces a row alias. For example,
`from p in Person select p.name` binds `p` to the current row. Without a
row binding, names in clauses resolve in the enclosing scope. Given
`enabled: bool`, `from Person where enabled count` returns the table's
row count when `enabled` is true and zero when it is false.

The source expression and `limit` count always use the enclosing scope.
For a sequence source, a row alias has the sequence's declared element
type, including when the sequence or the element is a named type. The
alias is visible in `where`, the `order by` keys, and terminal operands
such as a `select` projection, a `take` operand or bulk insert field
initializers. Nested queries can refer to enclosing bindings visible at
the point where they appear.

For example, this query selects people with at least one job. The inner
`where` can use both the outer person alias `p` and the inner job alias `j`.

```text
from p in Person
where from j in Job where j.owner == p.id exists
select p
```

### Pipeline evaluation

Edit statements begin with `insert`, `update` or `delete`. Pipeline
expressions begin with `from` and end with a terminal verb. A direct insert
of a row initializer, row value or sequence of row values begins with
`insert` in both statement and expression position.

Each clause processes the complete logical result of the preceding clause.

1. `from` supplies all rows of the source table in the query's state, or
   evaluates a sequence source once and supplies all its occurrences.
2. `where`, when present, tests its predicate for each input occurrence.
   Only occurrences for which the predicate is true reach the next stage.
3. `order by`, when present, evaluates the declared sort keys for every
   surviving occurrence and orders the stream by those keys.
4. `limit`, when present, evaluates its count once and takes the corresponding
   prefix of that stream.
5. The terminal verb consumes the resulting stream. Update and delete use
   the same selection rules.

| Terminal | Result |
| --- | --- |
| `select` | Projects values according to its [selector](#ordering-and-cardinality). |
| `take` | Removes selected table rows and returns their pre-edit values according to its selector. |
| `insert` | Inserts one row per occurrence into the identity-bearing destination and returns the new references. |
| `exists` | Returns `true` if at least one occurrence reaches the terminal, otherwise `false`. |
| `count` | Returns the number of occurrences as a checked `u64`. |

The `exists` and `count` terminals take just the input stream. Each
occurrence counts separately, including repeated elements of a sequence
source. For example, given `xs: seq<i64>` containing `[5, 5, 9]`,
`from n in xs where n == 5 count` returns `2`. A filter or limit that leaves
the stream empty gives `false` for `exists` and `0` for `count`.

These terminals evaluate no projection. Applying the standalone `exists`
or `count` operation to the result of a `select` first evaluates that
`select`, including its projection. The standalone operations also work
on existing sequence values, and prefix `exists` can still test optional
presence or reference liveness.

If a stage fails, that failure ends the pipeline. A later limit, selector
or consumer cannot suppress it. Short-circuiting within a predicate still
applies. An implementation may fuse stages or avoid materializing rows
when it preserves the permitted results, failures and edits.

Within a stage, occurrences may be evaluated in any order, even when the
stream has an established order. This applies to filters, sort keys,
projections and edit inputs. Operands within each expression still follow
the ordinary source-order rules. If more than one occurrence would fail,
any failure encountered in a permitted evaluation order may be reported.
The stream's specified result order and the rules for completing each
stage still apply.

For a sequence parameter `xs: seq<i64>` containing `[2, 0]`:

| Expression | Outcome |
| --- | --- |
| `from n in xs where 10 / n > 1 limit 1 select n` | Fails on the second predicate, even though the first row passes. |
| `from n in xs where 10 / n > 1 exists` | Fails on the second predicate, even though the first row passes. |
| `from n in xs order by 10 / n limit 0 select n` | Fails computing the sort key for zero. |
| `from n in xs order by 10 / n limit 0 count` | Fails computing the sort key for zero before reaching the limit. |
| `from n in xs where n != 0 order by 10 / n select n` | Returns `[2]`. The zero never reaches the sort. |
| `from n in xs limit 0 select 10 / n` | Returns an empty sequence. The projection has no input. |
| `from n in xs select first 10 / n` | Returns `some(5)`. Only the first occurrence is projected. |
| `from n in xs count` | Returns `2`. There is no projection. |
| `count(from n in xs select 10 / n)` | Fails evaluating the inner projection before the count. |
| `exists (from n in xs select 10 / n)` | Fails evaluating the inner projection before the presence test. |

### Ordering and cardinality

`where` filters rows. A table's scan order is unspecified. For a sequence,
filtering and projection preserve its order. `order by` establishes a new
order. A single key defaults to ascending. With multiple keys every direction
must be explicit. Ties can occur in either order, including for a sequence
source. The [Ninja example](../examples/ninja.schemaforge) uses descending priority
and then its ordinary integer job ID to choose a particular winner.

Each `order by` key must have a type that supports the ordering comparison
`<`. In v1 this includes integers and text, including named types derived
from either through any number of type declarations. Ascending order uses
numeric order for integers and unsigned-byte lexicographic order for text.
Descending order reverses the comparison. A key supplies no expected type
to a literal, so integer and text literals without other type context use
their ordinary defaults of `i64` and `text`.

For example, given `type Priority = i64;` and `job.priority: Priority`,
`order by job.priority desc` is valid. `order by 1` is also valid and
ties all occurrences. Boolean, enum and optional keys are static errors,
including named versions of those types. Equality support alone is
insufficient, even for an optional whose element type supports ordering.

`limit` counts rows before the final selector or projection. Its expression
is evaluated once in query state. The count must be an integer literal or
have a [built-in or named integer type](#built-in-integers). Zero selects no rows.
A count larger than the remaining stream selects all of it. A negative
count fails when the pipeline reaches the limit.

Given `type BatchSize = u64;` and `maximum: BatchSize`, the pipeline
`from n in xs limit maximum select n` takes up to `maximum` occurrences.
A named signed count also type-checks and fails at runtime if negative.

An integer literal count supplies its evaluated value directly, without
first defaulting to `i64`. For example, `limit 9223372036854775808` takes
all remaining occurrences if there are fewer than that count. Literal
digits larger than `18446744073709551615` fail the literal value check
before a cast, subscript or limit can use them.
Without an explicit order an unordered table limit can select different
subsets. A sequence limit preserves its prefix.

| Selector | Empty selection | Multiple occurrences | Successful result |
| --- | --- | --- | --- |
| Unqualified | Empty sequence | Use all occurrences | `seq<T>` |
| `maybe_one` | Absent | Failure | `optional<T>` |
| `just_one` | Failure | Failure | `T` |
| `at_least_one` | Failure | Use all occurrences | Nonempty `seq<T>` |
| `first`, `last` | Absent | Use the first or last occurrence | `optional<T>` |

Whether `maybe_one` or `just_one` receives the required number of
occurrences is a runtime condition, checked after filtering, ordering
and limiting. A cardinality failure occurs before evaluating the projection
or applying the edit. An implementation may omit the check when it can
prove the selector's cardinality requirement holds. For example, on a
direct scan of `Person`, `where id == p.id` with an enclosing `id` binding
fixes the generated identity and guarantees at most one match. That
guarantee also holds for `where p.address == MaybeAddress(some(a))` when
`address` is unique and `type MaybeAddress = optional<Address>;`.
An absent `wanted: MaybeAddress` in `where p.address == wanted` can instead
match multiple people with absent addresses and cause a cardinality failure.

For `xs: seq<Person>`, `from p in xs where p.id == id select maybe_one p`
fails if `xs` contains two occurrences of the same matching row. Each
occurrence counts. Adding `limit 1` bounds the selection to one occurrence
for either a table or a sequence. Earlier stages still follow the ordinary
pipeline evaluation rules, even with `limit 0`.

A sequence source supplies the order needed for `first` or `last`. A table
source needs an explicit order.

Ordinary `select` evaluates the projection for each row in its selected
stream, including when the resulting sequence is only counted or tested
for nonemptiness. A row beyond the limit contributes no projection.
`first` and `last` choose one row and then evaluate only its projection.
Either tied winner is permitted. On an empty stream neither selector
evaluates its projection.

## Procedures and edits

Statements execute in source order. A top-level call keeps its changes
private until it completes successfully. An ordinary failure anywhere in
the call, including in a nested call, restores the store to its pre-call
state. External host actions on the resource behind a copied handle are
outside this rollback guarantee.

### Edit evaluation

Insert, update, delete and take follow the same steps.

1. Start with the store state visible when the edit is reached. If the edit
   selects rows, follow the [pipeline rules](#pipeline-evaluation) and
   check any cardinality requirement on the resulting occurrences.
   Compute the proposed row additions, assignments or removals. All edit
   inputs are read-only and read the edit's starting state.
2. Apply the proposed changes together. If the edit removes rows, set
   optional reference fields in surviving rows to `none` wherever they
   point to rows removed by this edit.
3. Check uniqueness and stored-reference integrity on the resulting state.
   A surviving required reference to a removed row fails this check. A
   constraint failure reports the edit and the affected constraint as
   described under [Host results and failures](#host-results-and-failures).
4. On success, make the validated state visible to subsequent expressions,
   statements and nested calls in the same top-level call. Yield the edit's
   result if it has one.

Each edit must pass its checks before the call proceeds. In the
[Cataclysm example](../examples/cataclysm.schemaforge), `swap` exchanges two unique
squares in one update. Both assignments are in place when uniqueness is
checked. Two separate updates that would create an intermediate duplicate
fail at the first update.

Two rows can reference each other and be removed in the same edit because
neither row survives to the integrity check. If a third row has an optional
reference to either, that field is cleared in the same edit. If a later
statement fails, rollback restores both removed rows and the cleared field.

An implementation can stage changes, fuse pipeline stages or avoid copies
as long as it preserves the specified results, visible state and failures.

### Effects and control flow

A mutable context admits both read-only and mutating expressions. In an
immutable context every subexpression must be read-only. This is checked
even for branches and operands that runtime evaluation may skip.

| Context | Rules for effects |
| --- | --- |
| Named query bodies and all clauses of read-only pipelines | Immutable, including those evaluated inside a proc |
| Edit inputs, including selection clauses, insert operands and update assignments | Immutable. Compute inputs against the edit's starting state. |
| Proc initializers, returns, statement `if` conditions and `assert` conditions | May use a value-producing insert, a take, or a call to a value-returning proc. |
| Call arguments | Inherit the effect context of the call site. |
| Proc call as a statement | May call any proc. On success, the caller discards any returned value and continues with the callee’s edits visible. Failure propagates and rolls back the top-level call. |

A call to a value-returning proc yields its declared result type. The call
requires a mutable context even if the callee only reads the store. An
expression-form `if` passes its enclosing context to its condition and
both branches.

Evaluate a call's arguments in the caller's context before entering the
callee's body. The body runs in its own effect context and sees the state
after argument evaluation. If an argument fails, the body does not run
and the top-level call rolls back.

In a proc in the [MPD schema](../examples/mpd.schemaforge), the following binding
runs `append`, then the read-only `position_of` query sees the new entry.

```text
let position = position_of(append(song));
```

This has the same effect and result as binding the new entry's identity
with `let id = append(song);` and then using `position_of(id)`. The nested
call to `append` is a static error if the same expression occurs in a
query body, a select clause or an edit input, since each of those call
sites is immutable.

For example, suppose `try_reserve(id)` is a proc returning `bool`. In a
proc body, `if try_reserve(id) { … }` runs the call before choosing the
branch. Any edits it made remain visible even when it returns false.
`assert try_reserve(id);` also runs the call, but a false result rolls back
the entire top-level call, including those edits. A read-only query may
supply either condition. Using `where try_reserve(id)` in a query is a
static error.

Evaluate ordinary expression operands from left to right as written. Each
operand finishes, including its effects, before the next one begins. This
applies to call arguments, subscript receivers and indices, record field
values and sequence elements. If an operand fails, evaluation stops and
the failure propagates. `and` and `or` evaluate their right operand only
when needed. An `if` expression evaluates its condition and then only the
chosen branch. Generated code follows these rules regardless of the host
language's evaluation order.

For example, in a proc in the MPD schema, `[append("X"), append("Y")]`
appends `X` first and returns the two new references in that order. Given
`next_id: optional<ref<Entry>>`, consider the binding:

```text
let ids = [append("X"), require next_id, append("Y")];
```

If `next_id` is absent, `append("X")` runs first, `require` reports the
absence, and `append("Y")` is skipped. The top-level call rolls back the
append of `X`.

`assert condition;` runs in every build. A false condition aborts the call.
Failure while evaluating the condition reports that underlying check.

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

### Edit operations

**Insert.** `insert T { … }` supplies the complete data fields for one new row.
A single-row insert can stand alone as a statement for any table. In
expression position it requires an identity-bearing table and yields
`ref<T>`.

The field-initializer form requires braces immediately after the table
name. Parentheses make the operand an ordinary expression, which must
yield a whole row of the destination table or a sequence of such rows.
For `table Label { name: text }`, `insert Label { name = "blue" };` is
valid, while `insert Label ({ name = "blue" });` is a static error.
Parentheses can group an existing `Label` row expression, as in
`insert Label (row);`.

A bulk insert statement starts with `insert` and may target any table.
For `names: seq<text>` and `table Label { name: text }`, this statement
inserts one label per name.

```text
insert Label from name in names values { name = name };
```

A bulk insert expression starts with `from` and ends with the `insert`
clause. It requires an identity-bearing destination and yields
`seq<ref<T>>` in the selected stream's order. For
`table Person { identity id, name: text }`, this binding receives the
new references.

```text
let refs = from name in names insert Person { name = name };
```

Both bulk forms prepare one row per occurrence after filtering, ordering
and limiting. An empty stream inserts nothing and yields an empty sequence
in expression position.

To insert data from an ordinary record, specify the destination fields
in a field initializer. For example, with `type PersonDraft = { name: text };`
and `drafts: seq<PersonDraft>`, the first insert maps fields from a local
record and the second maps fields from each record in the sequence.

```text
let draft = PersonDraft({ name = "Ana" });
insert Person { name = draft.name };
insert Person from d in drafts values { name = d.name };
```

`insert Person draft;` and `insert Person drafts;` are static errors.
This rule applies to named and anonymous records, including records whose
field names and types match the table's data fields exactly.

A single-row insert also accepts a whole-row value of the destination
table's type. For example, `insert Person p` inserts a new row
using the data fields of `p`. If the table declares an identity, the store
generates a fresh one. The input value retains its original identity. A
row obtained by `select` can still be live; a row removed by `take` keeps
its former, now stale, identity. Reinsertion never makes that identity live
again. For an identity-free table the statement `insert T row;` inserts
the data and has no result.

Given `rows: seq<T>`, `insert T rows;` reinserts the sequence in one
atomic edit. Each occurrence contributes its data fields once, including
repeated occurrences of the same source row. In value position the result
is a `seq<ref<T>>` in input order. An empty sequence inserts nothing and
yields an empty result in value position.

Single-row, sequence and pipeline inserts all prepare the data fields,
then add a row for each prepared set of fields. Each new row gets a
distinct fresh identity if the table declares one. An insert applies all
its additions in a single edit.

Ordinary fields, including unique keys and references, copy as values. A
reference pointing to the source row still designates that row. Inserting
a live row that conflicts with a unique key, or attempting to store a stale
reference from a taken row, fails under the usual edit and rollback rules.
See the [reinsertion example](GRAMMAR.md#reinserting-a-row).

**Update.** `update` replaces the assigned fields of the selected rows
and has no result. Each right-hand side reads the edit's starting state,
so two assignments can exchange field values. Assigning the same field
twice in a `set` clause is a compile-time error.

**Delete and take.** `delete` removes the selected rows and has no result.
`take` removes the same way and returns the selected rows' values from
the edit's starting state. Both target stored table rows.
A `take` pipeline requires a table source and a row binding. The operand
after `take` and any cardinality qualifier must name that alias. For example,
`from p in Person take p` removes rows from `Person`.
`from Person take p`, `from p in Person take Other` and
`from p in saved_people take p`, where `saved_people: seq<Person>`, are
static errors.

To remove rows identified by a sequence `ids: seq<ref<Person>>`, use
`from p in Person where p.id in ids take p`. Each matching table row is
selected once, even if its reference appears multiple times in `ids`. A
taken identity is stale after the edit.

Update, delete and take accept filters, ordering and limits. For `update`
and `delete`, a cardinality qualifier follows the verb, as in
`delete just_one p in Person`. The three qualifiers use the same
cardinality checks as selection. They count selected rows, including
those whose assigned values happen to stay the same. The result shape of
`take` follows the selector table with the table row type as `T`. A
sequence result preserves the selected stream's order after `order by`
and `limit`.
For example, in the [VFS schema](../examples/vfs.schemaforge), the following removes
up to ten pending changes and returns them in ascending ticket order:

```text
from change in Pending order by change.ticket limit 10 take change
```

## Host arguments

Every argument to a query or proc called by the host must represent a
value of the declared parameter type. A binding may prevent construction
of malformed arguments through its API types or reject them before the
body runs, even when the parameter is unused. A runtime rejection for a
malformed representation uses a binding-defined error. Examples include
an undeclared enum member, an integer outside the declared type's range
and a reference that was never issued for the declared target table.
Every byte sequence is valid `text`.

Validation follows named specializations and applies recursively to
record fields, row data fields, sequence elements and present optional
payloads. An absent optional has no payload to validate. An opaque value
is a leaf with a binding-defined representation. Validation stops at
that boundary.

A reference issued by the receiving store is valid at entry even if its
target has since been removed. Navigation through a stale reference
fails with the missing-target diagnostic, and an edit that stores one
fails the stored-reference integrity check. A reference issued by a
different store fails at entry with the built-in wrong-store diagnostic,
even if its numeric representation matches a live row in the receiving
store. The origin identity carried by a whole row is exempt from this
store check. Ordinary references in the row's data fields still undergo
validation. The entry check applies to calls from the host. An extracted
row origin can pass through nested DSL calls under the
[row identity rules](#tables-identity-and-constraints).

```text
dialect 1;
schema host_arguments;

table Entry { identity id, label: text }

proc add(label: text, unused: seq<optional<ref<Entry>>>) {
  insert Entry { label = label };
}
```

Start with an empty store. In a binding that can represent a never-issued
reference, call `add` with `"example"` and a sequence containing a present
optional whose payload is that reference. The binding rejects the call
before the body runs, so `Entry` remains empty. Call `add` again with
`"example"` and a sequence containing an absent optional. The call
succeeds and inserts one row.

## Host value isolation

When a host call retains all or part of an argument in the store or in a
result, it captures the ordinary contents as values. The store and
returned results preserve those contents if the host mutates or replaces
the argument after the call returns. If the host mutates the representation
of a returned value, stored data and independently returned results retain
their contents. These rules apply recursively to text bytes, record
fields, sequence elements, present optional payloads and the captured
fields of whole-row values, including named specializations.

Successful query and proc results can be retained across later edits and
store destruction. This includes the pre-edit row values returned by
`take`. A binding may copy values, share immutable backing storage that
the result keeps alive, or use copy-on-write. At successful call
completion, a `take` result may take ownership of uniquely owned backing
storage for the removed rows.

A copied `ref<Table>` retains its store and row identity. Navigation
through it reads current store state and can fail if the target is gone.
A copied opaque handle may share its underlying resource. Host mutations
of that resource are outside the store's [rollback guarantee](#procedures-and-edits).

1. Start with an empty `Entry` table declaring `key: text` and
   `unique (key)`. Insert a row using a host byte buffer containing `alpha`,
   then overwrite the buffer with `omega`. Looking up `alpha` finds the
   inserted row, looking up `omega` misses, and inserting `alpha` again
   fails with a uniqueness diagnostic.
2. With that single row in `Entry`, the query body
   `from e in Entry select [e.key]` returns a `seq<seq<text>>`. Run the
   query twice to obtain `a` and `b`, each containing `[["alpha"]]`.
   In a mutable host representation, replace the first element of `a`'s
   inner sequence with `"omega"`. Reading `b` and running the query again
   both give `[["alpha"]]`. With immutable results, rebind `a` to a new
   value containing `[["omega"]]` and make the same observations.

## Host results and failures

Every generated query and proc returns a success-or-failure result. Its
signature is independent of whether its current body can fail. Rust uses
`Result` and C++ uses an equivalent value result. A resultless proc has an
empty success value. A lookup can succeed with absence.

Every query returns a value. Returned values follow the
[host value isolation rules](#host-value-isolation).

An ordinary error contains only its built-in diagnostic. Callers retain
inputs needed for retry. The diagnostic identifies the failing check and
its source location when it originates in schema code. For an edit that
violates a constraint, it gives the edit's source location and identifies
the affected constraint. A uniqueness failure identifies the table and
the source location of its `unique` clause. A stored-reference integrity
failure identifies the table and field holding the reference. For a
deletion blocked by a required reference, this is the surviving row's
table and field.

In the [VFS example](../examples/vfs.schemaforge), inserting a duplicate path
identifies the insert and the `unique (path)` clause in `Path`. Deleting
a `Path` row still referenced by a surviving `Pending` row identifies
the delete and `Pending.file`. Conflicting values are omitted. The first
failure in a permitted evaluation order is reported. An insert that
violates two unique keys may report either.

| Operation | Observable cause |
| --- | --- |
| Integer arithmetic or count | Zero divisor or an unrepresentable result, as applicable |
| Numeric cast | Value outside the destination range |
| Sequence subscript or limit | Invalid index or negative limit, respectively |
| `require` | Absent optional |
| `just_one` or `at_least_one` | Required selection empty |
| `maybe_one` or `just_one` | More than one selected occurrence |
| `assert` | Condition evaluated to false |
| Edit that violates a constraint | Affected uniqueness or stored-reference integrity check |
| Reference navigation | Missing target |
| [Host argument provenance check](#host-arguments) | Reference was issued by a different store |

Allocation, stack exhaustion and host resource cleanup failures follow the binding and
runtime. Any failure exposed as an ordinary Schemaforge error must honor
the whole-call rollback and diagnostic contract.

## Portability rationale for host bindings

A VFS caller can choose how to normalize paths before passing them to
the store. If it supplies `é` as U+00E9 and as U+0065 followed by U+0301,
the two spellings have distinct UTF-8 bytes and form distinct keys.
Normalizing on entry would merge them. Replacing malformed UTF-8 can
also merge keys, such as when the single bytes `FF` and `FE` each become
U+FFFD. A Unicode-native binding can expose byte-backed `text` and make
conversion to and from native strings explicit.
[Text semantics](#types-and-values) · [VFS case](case-studies/vfs.md)

A VFS caller can keep a batch returned by `drain` and process it after
the store is edited or destroyed. A borrowed view into a mutable store
buffer ties the batch to that buffer's contents and lifetime. A binding
can return an owned sequence or a view that keeps immutable backing
storage alive. Copying uses memory and time, while sharing can keep old
buffers alive until the last result releases them. A manually managed
binding needs a way for the caller to release that storage.
[Host value isolation](#host-value-isolation) · [VFS drain case](case-studies/vfs.md)

After a successful LevelDB `release`, a lookup through that pin misses.
A payload value returned earlier remains usable. The host binding
determines what copying the payload does and when its resource is cleaned
up. A shared owning handle is one possible representation. In a
garbage-collected binding, cleanup may happen later than the logical pin
release. Tying destruction to pin release could invalidate a payload
value the caller still holds.
[LevelDB case](case-studies/leveldb.md)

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
  update just_one file in File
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
