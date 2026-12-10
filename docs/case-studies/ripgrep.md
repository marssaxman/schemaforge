# ripgrep · explaining an ignore decision

In ripgrep 14.1.1, the ignore crate's single-file matcher has a compiled
glob set and a parallel vector of rule records. Adding a rule parses the
pattern, then appends to both structures. `matched_stripped` gets matching
indices, walks them in reverse, and filters directory-only rules. It
returns the winning rule with the decision. The directory walker also
combines several matchers. This extraction covers one matcher and its
direct-path query. [Builder and frozen matcher](https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/ignore/src/gitignore.rs#L306-L348)
· [Rule insertion](https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/ignore/src/gitignore.rs#L436-L520)
· [Winner selection](https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/ignore/src/gitignore.rs#L245-L268)
· [Walker composition](https://github.com/BurntSushi/ripgrep/blob/14.1.1/crates/ignore/src/dir.rs#L350-L430)

**Candidate schema.** The host loads rules with `add_rule`, supplying
unique ordinals that increase in declaration order. The host compiles
the patterns, matches a root-relative path, and passes the matching
ordinals and the directory flag to `decide`. The query filters the `Rule`
table by membership and directory eligibility, then picks the last row
in ordinal order. The result is an `optional<RuleInfo>` carrying the
decision alongside its ordinal, origin, original pattern, and directory
flag. The projection builds a `RuleInfo({ ... })` value explicitly.
A present result with `whitelist = true` is an explicit whitelist.
A present result with `whitelist = false` is an ignore decision. `none`
means that no rule is eligible.
[Example source](../../examples/ripgrep.schemaforge)

Load `*.tmp`, `!keep.tmp`, and `keep.tmp/` as rules 1, 2, and 3 from
the same `.gitignore`. Rule 2 is a whitelist, and rule 3 applies only to
directories. The following calls start after the host has matched the path
against the patterns, before it has applied directory eligibility.

| Path | Host call | Expected decision and provenance |
| --- | --- | --- |
| Regular file `keep.tmp` | `decide([1, 2, 3], false)` | Whitelist from rule 2, `!keep.tmp` |
| Directory `keep.tmp` | `decide([1, 2, 3], true)` | Ignore from rule 3, `keep.tmp/` |
| Regular file `other.tmp` | `decide([1], false)` | Ignore from rule 1, `*.tmp` |
| Regular file `keep.txt` | `decide([], false)` | `none` |

**Design checks.** The order and multiplicity of matching ordinals do not
affect eligibility. For the first two calls, `[3, 1, 2, 3]` gives the same
results as `[1, 2, 3]`. At the query boundary, `decide([3], false)` also
returns `none`, since directory filtering removes the only candidate.
A duplicate `add_rule` ordinal fails the uniqueness constraint and leaves
the original rule intact.
