# Schemaforge AST and KDL

The [v1 grammar](GRAMMAR.md) describes Schemaforge source syntax. The
`schemaforge::ir::ast` module represents that syntax and exposes
`parse_kdl` and `print_kdl` for exchanging trees. The KDL describes
unresolved syntax, so it can carry duplicate declarations, unknown
names, and other trees that will be rejected during static validation.

## Canonical form

A KDL document has one `document` node containing `dialect` and `schema`,
in that order. The dialect has the fixed integer argument `1`. The AST
stores the header's optional source span. Names are
`name` nodes with one string argument, including declaration names, field
labels, and references to names.

```kdl
document {
    dialect 1
    schema {
        name "example"
    }
}
```

The writer uses four spaces per level and ends the document with a newline.
Children follow the order specified below. Repeated children preserve
their order, including mixed declarations and table members, enum
members, duplicate names in a `unique` list, operands, arguments, sort
keys, and assignments. An absent optional child is omitted. A required
wrapper with an empty list is present as a bare node, such as
`parameters`, `arguments`, or an empty `block`. A present empty
`else` block therefore prints as a second `block` node. A node with a
scalar argument writes that argument before its optional `span` property.

The AST preserves explicit parentheses as `group` nodes, even with
zero local bindings. Binary operators encode precedence and associativity
through nesting. Comments, whitespace, separator placement, trailing
commas, and the spelling of string escapes are normalized away. Integer
tokens become decimal digit strings with separators removed. KDL encodes
those digits as a string to preserve values that exceed its signed integer
range, including literals that later fail Schemaforge's value checks.
A leading minus becomes a `unary` node. `text` holds the decoded UTF-8
string. The writer uses KDL escapes for control characters, including
`\u{0}` for NUL. `bool` uses the KDL Boolean argument `true` or `false`
and `none` has no argument.

## Source locations

An optional `span="start..end"` property records a zero-based, half-open
byte range in the original Schemaforge source. A node's range covers its
first through last source token, including the delimiters or terminator
of that construct where applicable. Name and operator nodes can carry
just the token range.
An expression body covers its first `let` or result expression through
the end of the result, inside the enclosing parentheses or query braces.
For structural wrappers such as `result` and `source`, the child carries
the source range.

The KDL reader preserves supplied spans and represents omitted spans as
`None`. For structural parser fixtures, omit spans from expected trees
and drop `span` properties from actual KDL nodes before comparing. For
focused tests, assert ranges on the relevant AST nodes or compare a
subtree with explicit spans. Parser-error fixtures record diagnostic
ranges separately.

## Node layout

The following tables give children in order. Brackets mark an optional
child and an asterisk marks a list. A name followed by parentheses
describes a wrapper and its contents. Terms such as *expression* accept
any node of that family.

### Declarations and types

| Node | Ordered children |
| --- | --- |
| `schema` | `name`, declaration* |
| `type` | `name`, type |
| `opaque` | `name` |
| `table` | `name`, table member* |
| `field` in a table or record type | `name`, type |
| `identity` | `name` |
| `unique` | `name`* |
| `query` | `name`, `parameters`(`parameter`*), `result`(type), `body` |
| `proc` | `name`, `parameters`(`parameter`*), [`result`(type)], `block` |
| `parameter` | `name`, type |
| `named-type`, `ref-type` | `name` |
| `optional-type`, `seq-type` | type |
| `enum-type` | `name`* |
| `record-type` | `field`* |

### Bodies, statements, and edits

| Node | Ordered children |
| --- | --- |
| `block` | statement* |
| `body` | `let`*, result expression |
| `let` | `name`, [`annotation`(type)], initializer expression |
| `return` | [expression] |
| `assert` | expression |
| statement `if` | condition expression, then `block`, [else `block`] |
| statement `call` | proc `name`, `arguments`(expression*) |
| statement or expression `insert` | destination `name`, operand expression |
| `bulk-insert` | destination `name`, `from`, `record` |
| `update` | [`cardinality`], `target`, selection clauses, `set`(`assign`*) |
| `delete` | [`cardinality`], `target`, selection clauses |
| `target` | [`binding`(`name`)], table `name` |
| `assign` | field `name`, expression |

### Pipelines

| Node | Ordered children |
| --- | --- |
| `pipeline` | `from`, terminal |
| `from` | [`binding`(`name`)], `source`(expression), selection clauses |
| Selection clauses within `from`, `update`, or `delete` | [`where`(expression)], [`order-by`(`key`*)], [`limit`(expression)] |
| `key` | expression, [`direction`] |
| terminal `select` | [`mode`], projection expression |
| terminal `take` | [`cardinality`], alias `name` |
| terminal `insert` | destination `name`, `record` |
| terminals `exists` and `count` | No children |

`cardinality` and `mode` carry a string argument with the source
keyword. `mode` accepts `first` and `last` as well as the cardinality
keywords. `direction` has the argument `"asc"` or `"desc"`. An omitted
direction on a single key stays omitted. The source parser enforces
grammar rules such as a nonempty `unique`, `enum`, or `set` list and
explicit directions on multiple sort keys. The KDL codec checks node
layout and token kinds.

### Expressions

| Node | Ordered children |
| --- | --- |
| `name-expr` | `name` |
| `integer`, `text`, `bool`, `none` | No children |
| `group` | `body` |
| `record` | `assign`* |
| `list` | expression* |
| `cast` | destination type, operand expression |
| `field` | base expression, field `name` |
| expression `call` | callee expression, `arguments`(expression*) |
| `index` | base expression, index expression |
| `unary` | `operator`, operand expression |
| `binary` | `operator`, left expression, right expression |
| expression `if` | condition expression, then expression, else expression |
| prefix `exists` | operand expression |

`operator` has a string argument with the source spelling. An insert
expression and a pipeline expression use the nodes listed above. Named
constructors and built-in calls have the ordinary expression `call`
shape. The AST leaves their interpretation to name resolution and type
checking.

## Worked fragments

The ordinary call `count(xs)` has a name expression as its callee.

```kdl
call {
    name-expr {
        name "count"
    }
    arguments {
        name-expr {
            name "xs"
        }
    }
}
```

In `from p in Person where exists from j in Job select j select p`,
the first `select` is inside the filter's `exists` operand.

```kdl
pipeline {
    from {
        binding {
            name "p"
        }
        source {
            name-expr {
                name "Person"
            }
        }
        where {
            exists {
                pipeline {
                    from {
                        binding {
                            name "j"
                        }
                        source {
                            name-expr {
                                name "Job"
                            }
                        }
                    }
                    select {
                        name-expr {
                            name "j"
                        }
                    }
                }
            }
        }
    }
    select {
        name-expr {
            name "p"
        }
    }
}
```

The operand of `insert T { value = 1 }` is a direct record initializer.

```kdl
insert {
    name "T"
    record {
        assign {
            name "value"
            integer "1"
        }
    }
}
```

The operand of `insert T ({ value = 1 })` is a grouped expression.
The group survives serialization so static validation can apply the
ordinary reinsertion rules to it.

```kdl
insert {
    name "T"
    group {
        body {
            record {
                assign {
                    name "value"
                    integer "1"
                }
            }
        }
    }
}
```
