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
