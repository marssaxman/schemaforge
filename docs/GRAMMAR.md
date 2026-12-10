# Schemaforge v1 grammar

A `.schemaforge` source file declares one schema. The grammar describes its tokens
and concrete syntax. The [language specification](LANGUAGE_SPEC.md) defines
types, name resolution, store operations and observable failures. Both
documents describe the v1 draft.

## Example

```text
dialect 1;
schema creatures;

type Square = { x: i64, y: i64, z: i64 };

table Occupant {
  monster: i64,
  square: Square,
  unique (monster),
  unique (square),
}

query square_of(id: i64) -> optional<Square> {
  from o in Occupant
  where o.monster == id
  select maybe_one o.square
}

proc swap(a: i64, b: i64) {
  let p = require square_of(a);
  let q = require square_of(b);

  update o in Occupant
    where o.monster == a or o.monster == b
    set square = if o.monster == a then q else p;
}
```

The two `require` expressions fail if either lookup misses. The update
computes both new squares from the same pre-edit state. The unique
constraint on squares is checked after both assignments.

## Tokens

- A `.schemaforge` source file must be valid UTF-8. A malformed byte sequence
  anywhere in the file or a leading UTF-8 BOM is a source error.
- Outside strings and comments, whitespace consists of ASCII space,
  horizontal tab, LF and CRLF. LF and CRLF are line endings. A lone CR or
  a non-ASCII space between tokens is a source error. For example,
  `dialect 1;\r\nschema demo;` is valid with the indicated CRLF line ending.
- A `//` comment runs to the next LF or CRLF, or to the end of the file.
  Strings and comments may contain Unicode text. An `if` statement ends
  with its closing block; other statements end with `;`. Blocks end with `}`.
- At each token boundary, use the longest matching token. Adjacent `>=`
  is one comparison token, including where the grammar expects a closing
  type delimiter. `let x: optional<i64>=none;` is a syntax error. Write
  `let x: optional<i64> = none;` to separate the delimiter and assignment.
- Identifiers match `[A-Za-z_][A-Za-z0-9_]*` and are case-sensitive.
  The single underscore is reserved. Every quoted word in the productions
  below is a reserved keyword except `dialect` and `count`. Both are
  identifier tokens with special meanings in specific positions. `dialect`
  introduces the initial [dialect header](LANGUAGE_SPEC.md#dialect-header),
  and `count` names a pipeline terminal when the parser expects one.
  Host-language keywords have no effect on lexical validity. `borrow`,
  `value` and `object` are ordinary identifiers.
- An integer token consists of decimal digits with optional single
  underscores between digits. After removing underscores, only `0` may
  start with zero. The minus sign is a separate operator. See
  [built-in integers](LANGUAGE_SPEC.md#built-in-integers) for literal bounds
  and [literal folding and reification](LANGUAGE_SPEC.md#literal-folding-and-reification)
  for compile-time checks.
- Strings use double quotes and cannot span lines. Recognized escapes are
  `\\`, `\"`, `\n`, `\r`, `\t` and `\0`. A digit from 0 to 7 immediately
  following `\0` is a lexical error.

## Declarations and statements

In the EBNF, quoted strings are literal tokens, commas concatenate,
`|` separates alternatives, brackets mark optional parts and braces mark
repetition. The lexical terminals are `identifier`, `integer` and `string`.

```ebnf
document       = dialect_header, schema_decl ;
dialect_header = "dialect", "1", ";" ;
schema_decl    = "schema", identifier, ";", { declaration } ;
declaration    = type_decl | opaque_decl | table_decl | query_decl | proc_decl ;

type_decl      = "type", identifier, "=", type, ";" ;
opaque_decl    = "opaque", identifier, ";" ;
table_decl     = "table", identifier, "{",
                 [ table_member, { ",", table_member }, [ "," ] ], "}" ;
table_member   = field_decl | identity_decl | unique_decl ;
field_decl     = identifier, ":", type ;
identity_decl  = "identity", identifier ;
unique_decl    = "unique", "(", identifier_list, ")" ;

query_decl     = "query", identifier, parameters, return_clause,
                 "{", expression_body, "}" ;
proc_decl      = "proc", identifier, parameters, [ return_clause ], block ;
return_clause  = "->", type ;
parameters     = "(", [ parameter, { ",", parameter }, [ "," ] ], ")" ;
parameter      = identifier, ":", type ;
type           = identifier
               | "ref", "<", identifier, ">"
               | "optional", "<", type, ">"
               | "seq", "<", type, ">"
               | "enum", "(", identifier_list, ")"
               | "{", [ type_field, { ",", type_field }, [ "," ] ], "}" ;
type_field     = identifier, ":", type ;

block          = "{", { statement }, "}" ;
let_binding    = "let", identifier, [ ":", type ], "=", expr, ";" ;
statement      = let_binding
               | "return", [ expr ], ";"
               | "assert", expr, ";"
               | "if", expr, block, [ "else", block ]
               | insert_stmt | update_stmt | delete_stmt | proc_call_stmt ;
proc_call_stmt = identifier, arguments, ";" ;
insert_stmt    = ( insert_expr
                 | "insert", identifier, from_pipeline, "values", record ), ";" ;
update_stmt    = "update", [ cardinality ], edit_target, selection_clauses,
                 "set", assignment,
                 { ",", assignment }, ";" ;
assignment     = identifier, "=", expr ;
delete_stmt    = "delete", [ cardinality ], edit_target, selection_clauses, ";" ;
edit_target    = [ row_binding ], identifier ;
row_binding    = identifier, "in" ;

from_pipeline  = "from", [ row_binding ], postfix_expr, selection_clauses ;
selection_clauses = [ "where", expr ], [ order_clause ], [ "limit", expr ] ;
pipeline_expr  = from_pipeline, pipeline_terminal ;
pipeline_terminal = "select", [ cardinality | "first" | "last" ], expr
                  | "take", [ cardinality ], identifier
                  | "insert", identifier, record
                  | "exists" | "count" ;
cardinality    = "maybe_one" | "just_one" | "at_least_one" ;
order_clause   = "order", "by", ( expr, [ sort_direction ]
                 | directed_key, ",", directed_key, { ",", directed_key } ) ;
directed_key   = expr, sort_direction ;
sort_direction = "asc" | "desc" ;
identifier_list = identifier, { ",", identifier }, [ "," ] ;
```

Repeated declarations in a single namespace are static errors, including duplicate
field names and enum members. See [names and scope](LANGUAGE_SPEC.md#names-and-scope).

The identifiers in `unique (a, b)` name data fields of the table that
support equality and inequality. A field may be listed more than once in
one clause. See the [uniqueness rules](LANGUAGE_SPEC.md#table-field-storage)
for equivalent declarations.

In `update` and `delete`, `p in Person` binds the current row to `p`.
A bare table name names the target when the edit needs no row binding.
An optional cardinality qualifier comes immediately after the verb, as
in `update just_one p in Person`. The `identifier` before `=` in a `set`
assignment names a destination data field, just as a field label does in
an insert. In the following example, the field label and built-in call
share the same spelling. See [names and scope](LANGUAGE_SPEC.md#names-and-scope).

```text
dialect 1;
schema counters;
table Stats { count: u64 }

proc record_size(xs: seq<i64>) {
  insert Stats { count = count(xs) };
}

proc refresh_sizes(xs: seq<i64>) {
  update Stats set count = count(xs);
}
```

A `from_pipeline` introduces one source, with an optional row binding.
For example, `from Person count` counts the rows without binding them.
`from p in Person where p.active count` binds `p` for the filter. All three
forms beginning with `from`, `update` or `delete` share the row binding and
the optional `where`, `order by` and `limit` clauses, in that order.
In a pipeline expression, `select`, `take`, `insert`, `exists` or `count`
completes that sequence. The `exists` and `count` terminals consist of
just the verb. A bulk insert statement starts with `insert`, followed by
the destination, the pipeline and `values`.
See [pipeline evaluation](LANGUAGE_SPEC.md#pipeline-evaluation) for the
rows and failures observed at each stage.

The `take` terminal requires a table source with a row binding. The final
identifier names the alias introduced by `from`. See
[Delete and take](LANGUAGE_SPEC.md#procedures-and-edits).

## Expressions

```ebnf
expression_body = { let_binding }, expr ;
expr           = pipeline_expr | insert_expr
               | if_expr | exists_expr | or_expr ;
insert_expr    = "insert", identifier, expr ;
if_expr        = "if", expr, "then", expr, "else", expr ;
exists_expr    = "exists", expr ;
or_expr        = and_expr, { "or", and_expr } ;
and_expr       = compare_expr, { "and", compare_expr } ;
compare_expr   = add_expr, [ ("==" | "!=" | "<" | "<=" | ">" | ">=" | "in"),
                            add_expr ] ;
add_expr       = multiply_expr, { ("+" | "-"), multiply_expr } ;
multiply_expr  = unary_expr, { ("*" | "/" | "%"), unary_expr } ;
unary_expr     = ("not" | "-" | "require"), unary_expr | postfix_expr ;
postfix_expr   = primary, { ".", identifier | arguments | "[", expr, "]" } ;
arguments      = "(", [ expr, { ",", expr }, [ "," ] ], ")" ;
primary        = identifier | integer | string | "true" | "false" | "none"
               | paren_expr | record | list | cast_expr ;
paren_expr     = "(", expression_body, ")" ;
cast_expr      = "cast", "<", type, ">", "(", expr, ")" ;
record         = "{", [ record_field, { ",", record_field }, [ "," ] ], "}" ;
record_field   = identifier, "=", expr ;
list           = "[", [ expr, { ",", expr }, [ "," ] ], "]" ;
```

Query braces and expression parentheses enclose an `expression_body`.
Each `let` ends with `;`. The required final expression supplies the
result and has no trailing semicolon. Ordinary `(expr)` has no bindings.
See [expression bodies](LANGUAGE_SPEC.md#expression-bodies) for scope,
typing and effects.

### Grouping and precedence

From tightest to loosest, postfix access, calls and subscripts bind first,
then unary `-`, `not` and `require`, multiplication/division/remainder,
addition and subtraction, one comparison or membership test, `and`, and `or`.
Binary arithmetic and Boolean chains group to the left. Write
`not (id in ids)` to negate membership.

The final projection of a query is an expression. In
`from x in T select x.id == id`, equality is part of the projection.
Parenthesize the entire query to use its result as a binary operand. A
complete query fits directly in a call argument. The `from_pipeline`
production parses the source as a postfix expression, after the optional
row binding. The [source rules](LANGUAGE_SPEC.md#pipeline-sources-and-aliases)
admit a bare table name or a sequence-valued expression. A nested query
used as the source needs parentheses.

`require x + 1` groups as `(require x) + 1`. `require row.owner` first reads
the field `row.owner`, then extracts its value. Write `(require owner).name`
to extract an optional reference before
[reading a target field](LANGUAGE_SPEC.md#table-field-storage). Parenthesize
a whole conditional or pipeline operand, as in
`require (if flag then a else b)` or
`require (from p in Person select maybe_one p)`.

Both forms of `if` take an `expr` as their condition. In the expression
form, `then` marks the end of the condition. For example,
`if require flag then 1 else 0` is valid when `flag` has type
`optional<bool>`. Both `if exists x then 1 else 0` and
`if (exists x) then 1 else 0` are valid when `x` is optional.
The `then` and `else` expressions must agree in type after ordinary
literal adaptation. Two scalar literal branches of the same class use
its default type. The enclosing effect context determines which [store effects](LANGUAGE_SPEC.md#procedures-and-edits)
are legal in a condition.

Prefix `exists` accepts a complete query as its operand. For example,
`exists from p in Person select p` has the same grouping as
`exists (from p in Person select p)`. The query includes its terminal
projection. In `from p in Person where exists from j in Job
where j.owner == p.id select j select p`, the first `select` projects the
matching jobs and the second projects the people who passed the filter.

Named scalar, enum, record, sequence, optional and reference constructors use ordinary call syntax,
as do constructors for specializations of opaque types and table row types.
Each takes one argument checked against its defining type. The `cast_expr` production parses the destination type and operand.
The [scalar cast rules](LANGUAGE_SPEC.md#scalar-casts) define
the permitted source and destination types. For example, `cast<seq<u64>>(xs)` parses but
is rejected during type checking.

The declarations in a `document` share a single
[schema namespace](LANGUAGE_SPEC.md#names-and-scope). Duplicate names are
a name-resolution error even when their declarations use different keywords.
Parameter names, `let` names and row aliases must also be distinct from
schema declarations and predeclared names. Field labels use their table
or record’s fields.
Forward type names are resolved before checking [value type definitions](LANGUAGE_SPEC.md#value-type-definitions)
for cycles.

The `statement` production accepts both `return;` and `return expr;`.
The proc declaration determines which form type-checks. The type checker
applies the [structural return rules](LANGUAGE_SPEC.md#procedures-and-edits) to a
value-returning proc’s block.

The grammar admits some expressions that need semantic checks. For
example, [table field storage](LANGUAGE_SPEC.md#table-field-storage) depends on
the field’s type definition. Assignment targets must be data fields and a
named query's body is read-only. The
[ordering and cardinality rules](LANGUAGE_SPEC.md#ordering-and-cardinality)
define how `maybe_one` and `just_one` handle multiple matches.

## Reinserting a row

Braces after the destination in `insert T { … }` supply the new row’s
fields. This special form requires the braces immediately after the table
name. A parenthesized operand is an ordinary expression and must yield an
existing row of type `T` or a sequence of those rows. An ordinary record supplies data
through explicit field initializers as described under
[Insert](LANGUAGE_SPEC.md#procedures-and-edits). A table name in a
constructor call such as `Label({ name = "blue" })` parses as a call and
fails type checking.

```text
dialect 1;
schema roster;

table Person { identity id, name: text }
table Label { name: text }

proc copy_labels() {
  let labels = from label in Label select label;
  insert Label labels;
}

proc duplicate(id: ref<Person>) -> ref<Person> {
  let p = from r in Person where r.id == id select just_one r;
  return insert Person p;
}

proc replace(id: ref<Person>) -> ref<Person> {
  let p = from r in Person where r.id == id take just_one r;
  return insert Person p;
}

proc duplicate_all() -> seq<ref<Person>> {
  let rows = from p in Person select p;
  return insert Person rows;
}

proc duplicate_twice(id: ref<Person>) -> ref<Person> {
  let copy = duplicate(id);
  return duplicate(copy);
}

proc add_copy(id: ref<Person>) {
  duplicate(id);
}
```

On success, `duplicate` leaves both identities live. `replace` leaves
the original identity stale. Both return a fresh reference to a row with
the original name. A missing ID fails the required selection.
`duplicate_all` reads the table once and inserts one copy per selected row.
Each returned reference identifies the new copy at that position in `rows`.
In `duplicate_twice`, the second call can read the row the first call
inserted. Both inserts commit together when the top-level call succeeds.
`add_copy` calls the same proc as a statement. For a live ID it adds a row
and discards the fresh reference. For a missing ID, the call fails.
