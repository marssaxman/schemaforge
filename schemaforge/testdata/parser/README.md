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
