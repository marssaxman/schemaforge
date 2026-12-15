"""Check Schemaforge syntax independently of the compiler."""

import argparse
from dataclasses import dataclass
from functools import lru_cache
import json
from pathlib import Path
import re
import sys


FIXTURES = Path(__file__).resolve().parent
ROOT = FIXTURES.parents[2]
GRAMMAR = ROOT / "docs" / "GRAMMAR.md"
CLI_FIXTURES = ROOT / "schemaforge-cli" / "tests" / "fixtures"

FENCE = re.compile(
    r"^```([a-zA-Z0-9_-]*)[ \t]*\r?\n(.*?)^```[ \t]*(?:\r?\n|\Z)",
    re.MULTILINE | re.DOTALL,
)
SCHEMA_HEADER = re.compile(r"(?:\s|//[^\n]*(?:\n|$))*(?:dialect|schema)\b")
WORD = re.compile(r"[A-Za-z_][A-Za-z_0-9]*")
DIGITS = re.compile(r"[0-9]+")
INTEGER = re.compile(r"(?:0|[1-9](?:_?[0-9])*)")
EBNF_TOKEN = re.compile(r'"[^"\r\n]*"|[A-Za-z_][A-Za-z_0-9]*|\S')
LEXICAL_RULES = {"identifier", "integer", "string"}
CONTEXTUAL_WORDS = {"dialect", "count"}
GROUPS = {"(": (")", None), "[": ("]", "optional"), "{": ("}", "repeat")}


class GrammarError(ValueError):
    pass


class SourceError(ValueError):
    pass


class EbnfReader:
    def __init__(self, ebnf):
        self.tokens = EBNF_TOKEN.findall(ebnf)
        self.index = 0
        self.production = "start of grammar"
        self.references = set()
        self.literals = set()

    def read(self):
        rules = {}
        while self.peek() is not None:
            name = self.take()
            if not WORD.fullmatch(name):
                raise GrammarError(f"expected a production name, found {name!r}")
            self.production = name
            if name in rules:
                raise GrammarError(f"duplicate production {name!r}")
            self.expect("=")
            rules[name] = self.alternatives()
            self.expect(";")

        undefined = self.references - rules.keys() - LEXICAL_RULES
        if undefined:
            raise GrammarError("undefined productions: " + ", ".join(sorted(undefined)))
        return rules

    def peek(self):
        return self.tokens[self.index] if self.index < len(self.tokens) else None

    def take(self):
        token = self.peek()
        if token is None:
            raise GrammarError(f"{self.production}: unexpected end of EBNF")
        self.index += 1
        return token

    def expect(self, expected):
        token = self.take()
        if token != expected:
            raise GrammarError(f"{self.production}: expected {expected!r}, found {token!r}")

    def alternatives(self):
        choices = [self.sequence()]
        while self.peek() == "|":
            self.take()
            choices.append(self.sequence())
        return choices[0] if len(choices) == 1 else ("choice", tuple(choices))

    def sequence(self):
        terms = [self.term()]
        while self.peek() == ",":
            self.take()
            terms.append(self.term())
        return terms[0] if len(terms) == 1 else ("sequence", tuple(terms))

    def term(self):
        token = self.take()
        if token in GROUPS:
            closer, kind = GROUPS[token]
            child = self.alternatives()
            self.expect(closer)
            return child if kind is None else (kind, child)
        if WORD.fullmatch(token):
            self.references.add(token)
            return ("rule", token)
        if token.startswith('"') and len(token) > 2 and token.endswith('"'):
            literal = token[1:-1]
            self.literals.add(literal)
            return ("literal", literal)
        raise GrammarError(f"{self.production}: expected an EBNF term, found {token!r}")


@dataclass(frozen=True)
class Token:
    kind: str
    text: str
    offset: int


@dataclass(frozen=True)
class Match:
    count: int
    detail: str = ""


def merge_ends(target, additions, multiplier=1):
    """Track the number of derivations reaching each end, saturated at two."""
    for end, count in additions.items():
        target[end] = min(2, target.get(end, 0) + multiplier * count)


class Grammar:
    def __init__(self, ebnf):
        reader = EbnfReader(ebnf)
        self.rules = reader.read()
        if "statement" in self.rules:
            self.rules.setdefault("block_body", ("repeat", ("rule", "statement")))

        self.keywords = {
            text for text in reader.literals if WORD.fullmatch(text)
        } - CONTEXTUAL_WORDS
        symbols = sorted(
            (text for text in reader.literals
             if not WORD.fullmatch(text) and not DIGITS.fullmatch(text)),
            key=lambda text: (-len(text), text),
        )
        patterns = [
            r"(?P<skip>(?:[ \t\n]|\r\n)+|//[^\n]*)",
            r'(?P<string>"(?:[^"\\\r\n]|\\(?:[\\"nrt]|0(?![0-7])))*")',
        ]
        if symbols:
            patterns.append("(?P<symbol>" + "|".join(map(re.escape, symbols)) + ")")
        patterns.extend([
            r"(?P<identifier>[A-Za-z_][A-Za-z_0-9]*)",
            r"(?P<integer>[0-9]+(?:_[0-9]+)*)",
        ])
        self.lexer = re.compile("|".join(patterns))

    def lex(self, source):
        if source.startswith("\ufeff"):
            raise SourceError("at byte 0: leading UTF-8 BOM")
        tokens = []
        offset = 0
        while offset < len(source):
            match = self.lexer.match(source, offset)
            if match is None:
                byte = len(source[:offset].encode("utf-8"))
                reason = (
                    "invalid string literal"
                    if source[offset] == '"'
                    else f"unexpected character {source[offset]!r}"
                )
                raise SourceError(f"at byte {byte}: {reason}")
            kind = match.lastgroup
            text = match[0]
            if kind == "integer" and not INTEGER.fullmatch(text):
                byte = len(source[:offset].encode("utf-8"))
                raise SourceError(f"at byte {byte}: invalid integer {text!r}")
            if kind == "identifier" and (text in self.keywords or text == "_"):
                kind = "reserved"
            if kind != "skip":
                tokens.append(Token(kind, text, offset))
            offset = match.end()
        return tokens

    def recognize(self, raw, start="document"):
        if start not in self.rules:
            raise GrammarError(f"unknown start production {start!r}")
        try:
            source = raw.decode("utf-8")
            tokens = self.lex(source)
        except UnicodeDecodeError as error:
            return Match(0, f"at byte {error.start}: invalid UTF-8 ({error.reason})")
        except SourceError as error:
            return Match(0, str(error))

        furthest = 0
        expected = set()
        active_rules = set()

        def miss(pos, label):
            nonlocal furthest
            if pos > furthest:
                furthest = pos
                expected.clear()
            if pos == furthest:
                expected.add(label)
            return {}

        @lru_cache(maxsize=None)
        def parse(expression, pos):
            kind, value = expression
            if kind == "rule" and value in self.rules:
                key = (value, pos)
                if key in active_rules:
                    raise GrammarError(f"left recursion through production {value!r}")
                active_rules.add(key)
                try:
                    return parse(self.rules[value], pos)
                finally:
                    active_rules.remove(key)

            if kind in ("rule", "literal"):
                token = tokens[pos] if pos < len(tokens) else None
                if kind == "literal":
                    if token and token.text == value:
                        return {pos + 1: 1}
                    return miss(pos, repr(value))
                if token and token.kind == value:
                    return {pos + 1: 1}
                return miss(pos, value)

            if kind == "sequence":
                ends = {pos: 1}
                for child in value:
                    next_ends = {}
                    for end, count in ends.items():
                        merge_ends(next_ends, parse(child, end), count)
                    ends = next_ends
                    if not ends:
                        break
                return ends

            if kind == "choice":
                ends = {}
                for child in value:
                    merge_ends(ends, parse(child, pos))
                return ends

            ends = {pos: 1}
            if kind == "optional":
                merge_ends(ends, parse(value, pos))
                return ends

            # Process reachable repetitions in token order so all earlier
            # derivations have contributed before extending a given position.
            for end in range(pos, len(tokens) + 1):
                if end not in ends:
                    continue
                next_ends = parse(value, end)
                if end in next_ends:
                    raise GrammarError("a repeated EBNF term matched empty input")
                merge_ends(ends, next_ends, ends[end])
            return ends

        try:
            ends = parse(("rule", start), 0)
            count = ends.get(len(tokens), 0)
        finally:
            parse.cache_clear()

        if count == 2:
            return Match(2, "ambiguous: at least two complete parses")
        if count == 1:
            return Match(1)
        if ends:
            miss(max(ends), "end of input")
        if furthest < len(tokens):
            token = tokens[furthest]
            byte = len(source[:token.offset].encode("utf-8"))
            found = repr(token.text)
        else:
            byte = len(raw)
            found = "end of input"
        choices = ", ".join(sorted(expected))
        return Match(0, f"at byte {byte}: found {found}; expected {choices}")


@dataclass(frozen=True)
class Case:
    name: str
    source: bytes
    start: str = "document"
    accepted: bool = True


def fenced_blocks(path):
    contents = path.read_bytes().decode("utf-8")
    for match in FENCE.finditer(contents):
        line = contents.count("\n", 0, match.start(2)) + 1
        yield match[1], line, match[2]


def repository_grammar():
    blocks = [body for kind, _, body in fenced_blocks(GRAMMAR) if kind == "ebnf"]
    if not blocks:
        raise GrammarError(f"{GRAMMAR.relative_to(ROOT)} has no EBNF blocks")
    return Grammar("\n".join(blocks))


def repository_case(path, accepted=True):
    return Case(path.relative_to(ROOT).as_posix(), path.read_bytes(), accepted=accepted)


def regression_cases():
    inventory = json.loads((FIXTURES / "grammar_probes.json").read_text(encoding="utf-8"))
    for group, accepted in (("accept", True), ("reject", False)):
        for probe in inventory[group]:
            yield Case(
                f"probe/{probe['name']}", probe["source"].encode("utf-8"),
                probe["start"], accepted,
            )
    for path in sorted(FIXTURES.rglob("*.schemaforge")):
        accepted = path.with_suffix(".ast.kdl").is_file()
        rejected = path.with_suffix(".err.txt").is_file()
        if accepted == rejected:
            raise ValueError(f"{path.relative_to(ROOT)}: expected exactly one .ast.kdl or .err.txt")
        yield repository_case(path, accepted=accepted)
    for group in ("end-to-end", "conformance"):
        for path in sorted((CLI_FIXTURES / group).glob("*/*.schemaforge")):
            yield repository_case(path)


def documentation_cases():
    for path in sorted((ROOT / "examples").glob("*.schemaforge")):
        yield repository_case(path)
    for path in [ROOT / "README.md", *sorted((ROOT / "docs").rglob("*.md"))]:
        for kind, line, source in fenced_blocks(path):
            if kind in ("text", "schemaforge") and SCHEMA_HEADER.match(source):
                name = f"{path.relative_to(ROOT).as_posix()}:{line}"
                yield Case(name, source.encode("utf-8"))


def run_cases(grammar, label, cases):
    passed = 0
    failed = 0
    for case in cases:
        result = grammar.recognize(case.source, case.start)
        if result.count == int(case.accepted):
            passed += 1
            continue
        failed += 1
        expected = "one complete parse" if case.accepted else "rejection"
        observed = result.detail or "one complete parse"
        print(f"{case.name} ({case.start}): expected {expected}; {observed}", file=sys.stderr)
    print(f"{label}: {passed} passed, {failed} failed")
    return failed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=("regression", "docs", "all"), help="default: regression")
    parser.add_argument("--start", help="start production for supplied files; default: document")
    parser.add_argument("files", type=Path, nargs="*", help="check these files as accepted syntax")
    args = parser.parse_args()
    if args.files and args.suite:
        parser.error("choose a suite or supply files")
    if args.start and not args.files:
        parser.error("--start requires a file")
    try:
        grammar = repository_grammar()
        if args.files:
            cases = (
                Case(str(path), path.read_bytes(), args.start or "document")
                for path in args.files
            )
            return int(bool(run_cases(grammar, "Files", cases)))
        suite = args.suite or "regression"
        failed = 0
        if suite in ("regression", "all"):
            failed += run_cases(grammar, "Regression syntax", regression_cases())
        if suite in ("docs", "all"):
            failed += run_cases(grammar, "Documentation syntax", documentation_cases())
        return int(bool(failed))
    except (OSError, ValueError) as error:
        print(f"Grammar check failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
