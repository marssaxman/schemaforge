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

**Schema sketch.** `Rule(ordinal unique, origin, original_text, action,
only_dir)`. Have the host compile the glob set and supply matching rule
ordinals for a root-relative path. Join them to Rule, discard directory-only
matches for files, and choose the greatest remaining ordinal. Return an
optional pair of action and rule. A later layer needs to distinguish an
explicit whitelist from absence of a decision.

Load `*.tmp`, `!keep.tmp`, and `keep.tmp/` in that order in one directory.

| Direct query | Expected result |
| --- | --- |
| Regular file keep.tmp | Whitelist from rule 2. Rule 3 matches the name but requires a directory. |
| Directory keep.tmp | Ignore from rule 3. |
| Regular file other.tmp | Ignore from rule 1. |
| Regular file keep.txt | No match. |

**Design test.** Supply the matching IDs in a different order and expect
the same winner. A scan over eligible rules with an explicit ordinal can
serve as the oracle. This exercises ordering, provenance, and a host
predicate while keeping path normalization and glob parsing in the host.
