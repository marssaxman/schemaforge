# Parser fixtures

Each `.schemaforge` file is a complete source input. Read it as raw bytes
so the case retains its line endings and any invalid encoding. The
[Git attributes](.gitattributes) preserve those bytes across checkouts.

Accepted inputs have an independently written `.ast.kdl` sibling in the
[AST KDL format](../../../docs/AST_KDL.md). These structural expectations
omit spans. An accepted parse can still fail static validation, as in
the duplicate-name and unresolved-type cases.

Rejected inputs have an `.err.txt` sibling. The `span START..END` line gives
a zero-based, half-open byte range in the original input. For an expected
token at end of input, both offsets equal the input length. The
`cause MESSAGE` line describes the expected diagnostic.

## Independent grammar check

The Python 3 checker reads the EBNF blocks in
[the grammar specification](../../../docs/GRAMMAR.md). It counts complete
parses up to two. Each accepted input must have one complete parse, and
each rejected input must have zero.

Run the regression check from the repository root.

```sh
python3 schemaforge/testdata/parser/check_grammar.py
```

This checks [the named probes](grammar_probes.json), the raw-byte parser
fixtures, and any test-owned schemas under
`schemaforge-cli/tests/fixtures/{end-to-end,conformance}/<scenario>/<schema_name>.schemaforge`.
The filename stem matches the schema declaration.
Each named probe gives its own starting production. `block_body` starts
with a possibly empty sequence of statements. Fixture sibling names
specify which sources are accepted or rejected. AST and diagnostic span
comparisons belong to the Rust parser tests.

The documentation check discovers `examples/*.schemaforge` and fenced
`text` or `schemaforge` blocks in the README and docs that begin with
`dialect` or `schema` after any leading comments and whitespace. This
includes the worked file registry. Run it separately or use `--suite all`
to run both checks.

```sh
python3 schemaforge/testdata/parser/check_grammar.py --suite docs
python3 schemaforge/testdata/parser/check_grammar.py examples/people.schemaforge
```

Supply `--start` with a file to check a fragment such as `expr`.
Run the checker’s own focused tests with:

```sh
python3 -B -m unittest discover -s schemaforge/testdata/parser -p test_check_grammar.py
```

## Corpus validation and parser comparison

Run the Rust corpus check from the repository root.

```sh
cargo test -p schemaforge --test parser_corpus -- --nocapture
```

The check inventories source and expectation files recursively and
flags missing, duplicate, or orphaned expectations. It reads each
source as bytes, checks diagnostic ranges against the input length, and
uses the AST codec to validate canonical KDL. Run the independent grammar
check above to verify the expected syntax outcomes against the EBNF.

Set `SCHEMAFORGE_PARSER_FILTER` to select one or more families or fixture
paths for validation. Paths are relative to this directory, and multiple
selectors are comma-separated.

```sh
SCHEMAFORGE_PARSER_FILTER=expressions cargo test -p schemaforge --test parser_corpus validate_parser_corpus -- --nocapture
```

The [comparison helper](../../tests/support/parser_corpus.rs) uses the
same inventory and accepts a parser adapter. The adapter receives
the fixture path and original bytes, and returns an AST or a diagnostic
with a cause and byte range. The comparison removes AST span properties
before checking the canonical KDL. For errors it compares the cause
summary and byte range. Mismatches are printed as line diffs in fixture
path order.

The production parser test compares every fixture in the corpus. The
test-owned People schema has a separate AST check. Rust unit tests also
run the shared grammar probes and smoke-test the public examples and
complete schema snippets in the docs.

## Source bytes and tokens

Case names in this table are under [`source/`](source/).

| Grammar rule or token class | Cases |
| --- | --- |
| UTF-8 and BOM | `utf8-bom`, `invalid-utf8-in-comment`, `truncated-utf8-at-eof` |
| Whitespace and comments | `ascii-whitespace-crlf` covers spaces, tabs, CRLF, Unicode in comments, and a comment at EOF. `lone-cr`, `non-ascii-space`, `vertical-tab`, and `form-feed` reject other separators. |
| `identifier` | `contextual-identifiers` covers case sensitivity, an underscore prefix, a trailing digit, contextual `count` and `dialect`, and ordinary names such as `fn` and `borrow`. Rejections are `identifier-leading-digit`, `non-ascii-identifier`, `reserved-keyword`, and `reserved-underscore`. |
| `string` | `utf8-and-escapes` covers Unicode, every recognized escape, and NUL escapes followed by 8 or 9. Rejections are `newline-in-string`, `octal-looking-escape`, `unknown-string-escape`, and `unterminated-string`. |
| `integer` | `integer-spellings` covers zero, separators, unary minus, and digits above the value limit. Rejections are `leading-zero`, `underscored-leading-zero`, `doubled-digit-separator`, `trailing-digit-separator`, and `adjacent-integer-and-name`. |
| Longest match and token boundaries | `longest-match` covers `->`, `==`, `!=`, `<=`, and `>=` with adjacent tokens. `split-comparison` rejects `> =`. `type-close-before-equals` and `type-close-joins-equals` contrast the type closer followed by an assignment with the single `>=` token. |

## Headers

Case names in this table are under [`headers/`](headers/).

| Production | Cases |
| --- | --- |
| `document` | `minimal` covers a schema with no declarations. `empty-source`, `missing-dialect`, `missing-schema`, `repeated-dialect`, and `repeated-schema` pin the number and order of headers. |
| `dialect_header` | `unsupported-dialect` names the requested and supported versions. `noninteger-dialect` and `missing-dialect-semicolon` cover the number and terminator. |
| `schema_decl` | `missing-schema-name` and `missing-schema-semicolon` cover the required name and terminator. |

## Declarations and signatures

Case names in this table are under [`declarations/`](declarations/).

| Production | Cases |
| --- | --- |
| `declaration`, `type_decl`, `opaque_decl` | `table-members` and `operation-signatures` preserve mixed declaration order. `duplicate-names` preserves repeated declarations and member names. `opaque-missing-semicolon` pins the opaque terminator. |
| `table_decl`, `table_member`, `field_decl` | `table-members` covers empty, single, and multiple members, a trailing comma, and interleaved member forms. `empty-table-with-comma`, `table-double-comma`, `table-missing-comma`, and `table-extra-semicolon` cover malformed boundaries. |
| `identity_decl`, `unique_decl`, `identifier_list` | `table-members` covers identity names, singleton and composite keys, and trailing commas. `duplicate-names` keeps repeated key names. Rejections are `typed-identity`, `unique-without-parentheses`, `empty-unique`, and `unique-missing-comma`. |
| `query_decl`, `proc_decl`, `return_clause` | `operation-signatures` covers query results, procs with and without a result, and empty proc blocks. Rejections are `query-missing-result`, `proc-missing-result-type`, and `split-return-arrow`. |
| `parameters`, `parameter` | `operation-signatures` covers empty, single, and multiple parameters, including trailing commas. Rejections are `empty-parameters-with-comma`, `parameters-double-comma`, and `parameters-missing-comma`. |

## Types

Case names in this table are under [`types/`](types/).

| Production | Cases |
| --- | --- |
| `type_decl` | `type-forms`, `missing-equals`, `missing-semicolon` |
| `type` | `type-forms` covers named, reference, optional, sequence, enum, and record types. It also covers nested adjacent closers and unresolved names. Rejections are `ref-requires-name`, `empty-optional`, `seq-trailing-comma`, and `nested-missing-close`. |
| `identifier_list` in an enum | `type-forms` covers one or more members and a trailing comma. Rejections are `empty-enum` and `enum-double-comma`. |
| `type_field` | `type-forms` covers empty, single, and multiple record fields, including a trailing comma. Rejections are `empty-record-with-comma` and `record-semicolon-separator`. |

## Expressions and expression bodies

Case names in this section are under [`expressions/`](expressions/).
Related expressions share a list result so their expected subtrees can
be compared side by side. The fixtures use distinct operands to make
reversed operands and incorrect grouping visible.

| Production | Accepted cases |
| --- | --- |
| `or_expr`, `and_expr`, `compare_expr` | `boolean-precedence` puts the tighter operator first and second at both precedence boundaries. `boolean-chains` pins left-associative `or` and `and`. `comparison-operators` covers every comparison and membership operator. |
| `compare_expr`, `add_expr`, `multiply_expr`, `unary_expr` | `arithmetic-precedence` covers comparison/addition, addition/multiplication, and multiplication/unary in both orders. `arithmetic-chains` pins subtraction, division, and mixed operators at the same precedence. |
| `unary_expr`, `exists_expr`, `paren_expr` | `parenthesized-comparisons` tests grouping on both sides of equality and around membership. `unary-and-exists` distinguishes the operand boundaries of `require` and prefix `exists`, including field access and stacked prefixes. |
| `postfix_expr`, `arguments` | `postfix-chain` alternates calls, fields, and subscripts and compares a unary expression around a subscript with a subscript around a grouped unary expression. `call-argument-lists` covers empty, single, and multiple arguments, including trailing commas. |
| `primary`, `list`, `record`, `record_field`, `cast_expr` | `collection-literals` covers names and scalar literals, empty and populated lists and records, and trailing commas. `casts-and-postfix` covers a compound operand, nested destination type, and postfix suffixes after a cast or list. `ill-typed-operator` and `ill-typed-cast` are accepted syntax for deliberate static errors. |
| `expression_body`, `let_binding`, `paren_expr` | `query-local-lets` and `group-local-lets` preserve ordered annotated and unannotated bindings followed by the result expression. |
| `if_expr` | `conditional-boundaries` covers nested conditions, `exists` and `require` in the test, and the boundary between the else branch and an enclosing binary expression. |
| `pipeline_expr` within `expr`, `paren_expr`, and `arguments` | `pipeline-projection-boundary` puts equality inside and outside a projection. `pipeline-arguments-and-sources` covers a bare pipeline argument, a grouped pipeline with a postfix subscript, and a grouped pipeline source. `pipeline-prefixes` compares grouped and bare pipelines under `exists` and applies `require` to grouped expressions. `nested-pipeline-terminals` pins both projections with and without explicit grouping in the filter. |

| Production | Rejected cases |
| --- | --- |
| `compare_expr` | `ordered-comparison-chain`, `equality-comparison-chain`, `membership-then-comparison`, `comparison-then-membership` |
| `expression_body`, `let_binding` in queries | `empty-query-body`, `query-lets-without-result`, `query-result-semicolon`, `query-extra-expression`, `query-let-missing-semicolon`, `query-let-missing-annotation-type`, `query-missing-close` |
| `paren_expr`, `let_binding` in groups | `empty-parentheses`, `group-lets-without-result`, `group-result-semicolon`, `group-let-missing-semicolon`, `group-missing-close` |
| `postfix_expr`, `arguments` | `empty-index`, `empty-call-with-comma`, `call-double-comma`, `call-missing-comma` |
| `list`, `record`, `record_field` | `empty-list-with-comma`, `list-double-comma`, `empty-record-literal-with-comma`, `record-field-colon`, `record-missing-field-value` |
| `cast_expr` | `cast-missing-operand`, `cast-missing-type-close`, `cast-extra-operand` |
| `if_expr`, `exists_expr`, and their use as operands | `if-missing-then`, `if-missing-else`, `if-missing-then-expression`, `bare-conditional-operands`, `exists-missing-operand`, `bare-exists-arithmetic-operand` |
| `unary_expr`, `compare_expr`, `from_pipeline` | `bare-require-exists`, `bare-require-conditional`, `bare-require-pipeline`, `bare-pipeline-comparison-operand`, `bare-nested-pipeline-source` |

## Pipelines, statements, and edits

### Generated matrices

Each fixture in [`pipelines/matrix/`](pipelines/matrix/) is a full script
with a canonical AST expectation. The [generator](pipelines/generate.py)
pairs explicit source fragments with expected KDL subtrees. Run it from
the repository root to regenerate or verify the checked-in pairs.

```sh
python3 schemaforge/testdata/parser/pipelines/generate.py
python3 schemaforge/testdata/parser/pipelines/generate.py --check
```

The clause-presence matrix crosses four productions and two target
forms with eight clause patterns, for 64 fixtures. Each `bare` case
omits the row binding and each `bound` case adds `item in`.
The suffixes are `none`, `where`, `order`, `limit`, `where-order`,
`where-limit`, `order-limit`, and `where-order-limit`. Present clauses
appear in source order as `where`, `order by`, then `limit`.

| Filename prefix | Production and checked shape |
| --- | --- |
| `from-{bare,bound}-` | `from_pipeline` in a query result with a `select` projection, with and without a `row_binding` |
| `bulk-{bare,bound}-` | Bulk `insert_stmt` with a `from_pipeline` followed by `values` and a record |
| `update-{bare,bound}-` | `update_stmt` with an `edit_target` and a `set` list |
| `delete-{bare,bound}-` | `delete_stmt` with an `edit_target` |

The companion matrices share scripts across closely related forms.

| Filename suffix | Coverage |
| --- | --- |
| `-directions` | For each of the four productions and both target forms, one key with each `sort_direction` (`asc` or `desc`), all four ordered two-key direction pairs, and a mixed three-key example. The clause-presence matrix supplies an undirected single key. |
| `-terminals` | Both `from` forms exercise every `pipeline_terminal`. `select` appears alone and with each cardinality, `first`, or `last`. `take` appears alone and with each cardinality. `exists`, `count`, and terminal `insert` each have their own subtree. A bare `take` source exercises syntax that fails static validation. |
| `-cardinalities` | For `update` and `delete` with either target form, the absent qualifier and each `cardinality` (`maybe_one`, `just_one`, and `at_least_one`) precede the same selection clauses. The `just_one` update also pins a two-assignment list. |

### Focused cases

Case names in these tables are under [`pipelines/`](pipelines/).

| Production or boundary | Accepted cases |
| --- | --- |
| `statement`, `block`, `let_binding`, `proc_call_stmt` | `statement-forms` covers typed and untyped bindings, assertions, both return forms, calls with zero or more arguments, and statement `if` with an absent, empty, or populated else block. It also shows the distinct expression `if` tree. |
| `insert_stmt`, `insert_expr`, terminal `insert` | `insert-operands` distinguishes direct and grouped records, bare and grouped row values, sequence operands, and insert expressions used as values. `empty-insert-record` covers an empty record. `bulk-insert-statement-and-value` pairs the `values` statement with the terminal that returns inserted references. |
| Terminal `take` | `query-body-take` is accepted syntax whose edit effect fails the read-only query check. `take-syntax-only` preserves a missing binding, a wrong alias, and a sequence source for static validation. |
| `from_pipeline`, `postfix_expr`, nested `pipeline_expr` | `nested-pipeline-boundaries` puts pipelines in a source, predicate, sort-key call, and projection. `postfix-pipeline-sources` covers a list, call, subscript and field chain, and grouped infix expression. |
| `selection_clauses`, `assignment` in edits | `edit-clause-values` pins a pipeline inside an update assignment, a conditional assignment after a comma, and a nested pipeline inside a delete predicate before its limit. |

| Production or boundary | Rejected cases |
| --- | --- |
| `selection_clauses` order | `from-where-limit-order`, `from-order-where-limit`, `from-order-limit-where`, `from-limit-where-order`, `from-limit-order-where`, `update-order-before-where`, `delete-order-after-limit`, `bulk-order-after-limit` |
| Clause repetition and operands | `repeated-where`, `repeated-order`, `repeated-limit`, `missing-limit-value`, `missing-where-value` |
| Source and row binding | `missing-from-source`, `repeated-row-binding`, `ungrouped-infix-source` |
| `order_clause`, `directed_key` | `order-missing-by`, `order-missing-key`, `order-missing-leading-direction`, `order-missing-middle-direction`, `order-missing-final-direction`, `order-trailing-comma`, `order-doubled-direction` |
| Missing terminal or malformed `select` | `missing-pipeline-terminal`, `missing-select-projection`, `select-stacked-modes`, `select-cardinality-then-last` |
| Terminal `take` | `take-first`, `take-last`, `take-missing-alias`, `take-field-as-alias` |
| Terminals `exists` and `count` | `exists-with-qualifier`, `exists-with-projection`, `count-with-qualifier`, `count-with-projection` |
| Terminal `insert` | `insert-terminal-with-qualifier`, `insert-terminal-with-values`, `insert-terminal-with-group` |
| Edit qualifiers | `update-first-qualifier`, `update-cardinality-after-target`, `delete-last-qualifier`, `delete-cardinality-after-target`, `delete-stacked-cardinalities` |
| `update_stmt`, `delete_stmt`, `assignment` | `update-missing-set`, `update-empty-set`, `update-assignment-colon`, `update-trailing-assignment-comma`, `update-where-after-set`, `delete-with-set` |
| Insert statement and expression boundaries | `insert-missing-operand`, `bulk-missing-values`, `bulk-values-require-record`, `bulk-statement-as-expression`, `bare-insert-pipeline-statement` |
| Statement and expression `if` | `statement-if-with-then`, `expression-if-with-block`, `statement-if-semicolon`, `statement-else-if` |
| Other statement boundaries | `assert-missing-expression`, `return-missing-semicolon`, `proc-call-missing-semicolon`, `proc-call-with-postfix`, `bare-literal-statement` |
