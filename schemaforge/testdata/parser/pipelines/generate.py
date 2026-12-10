"""Generate the pipeline matrices from source fragments and explicit KDL trees."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from itertools import product
import json
from pathlib import Path


@dataclass(frozen=True)
class Node:
    tag: str
    children: tuple = ()
    argument: str | int | None = None


@dataclass(frozen=True)
class Fragment:
    source: str
    tree: Node


def node(tag, *children):
    return Node(tag, children)


def atom(tag, argument):
    return Node(tag, argument=argument)


def name(value):
    return atom("name", value)


def variable(value):
    return node("name-expr", name(value))


def field(bound, label, fallback):
    if bound:
        return Fragment(f"item.{label}", node("field", variable("item"), name(label)))
    return Fragment(fallback, variable(fallback))


def binding(bound):
    return (node("binding", name("item")),) if bound else ()


def order_clause(bound, directions):
    possible_keys = [
        field(bound, "rank", "high"),
        field(bound, "id", "low"),
        field(bound, "label", "label_value"),
    ]
    source_keys = []
    ast_keys = []
    for key, direction in zip(possible_keys, directions):
        if direction:
            source_keys.append(f"{key.source} {direction}")
            ast_keys.append(node("key", key.tree, atom("direction", direction)))
        else:
            source_keys.append(key.source)
            ast_keys.append(node("key", key.tree))
    return Fragment("order by " + ", ".join(source_keys), node("order-by", *ast_keys))


def clause_options(bound):
    predicate = field(bound, "enabled", "enabled")
    return (
        ("where", Fragment(f"where {predicate.source}", node("where", predicate.tree))),
        ("order", order_clause(bound, (None,))),
        ("limit", Fragment("limit 2", node("limit", atom("integer", "2")))),
    )


def from_source(bound, clauses):
    return Fragment(
        " ".join([
            "from", "item in Input" if bound else "Input",
            *(clause.source for clause in clauses),
        ]),
        node(
            "from", *binding(bound), node("source", variable("Input")),
            *(clause.tree for clause in clauses),
        ),
    )


def record(bound):
    value = field(bound, "label", "label_value")
    return Fragment(
        f"{{ label = {value.source} }}",
        node("record", node("assign", name("label"), value.tree)),
    )


def pipeline(source, terminal):
    return Fragment(
        f"{source.source} {terminal.source}", node("pipeline", source.tree, terminal.tree),
    )


def select_terminal(bound, mode=None):
    value = field(bound, "rank", "projected")
    modifier = (atom("mode", mode),) if mode else ()
    prefix = f"select {mode}" if mode else "select"
    return Fragment(f"{prefix} {value.source}", node("select", *modifier, value.tree))


def take_terminal(mode):
    modifier = (atom("cardinality", mode),) if mode else ()
    prefix = f"take {mode}" if mode else "take"
    return Fragment(f"{prefix} item", node("take", *modifier, name("item")))


def insert_terminal(bound):
    values = record(bound)
    return Fragment(f"insert Output {values.source}", node("insert", name("Output"), values.tree))


def operation(kind, bound, clauses, mode=None):
    if kind == "from":
        return pipeline(from_source(bound, clauses), select_terminal(bound, mode))
    if kind == "bulk":
        source = from_source(bound, clauses)
        values = record(bound)
        return Fragment(
            f"insert Output {source.source} values {values.source};",
            node("bulk-insert", name("Output"), source.tree, values.tree),
        )

    target = "item in Input" if bound else "Input"
    prefix = f"{kind} {mode}" if mode else kind
    source = " ".join([prefix, target, *(clause.source for clause in clauses)])
    modifier = (atom("cardinality", mode),) if mode else ()
    children = (
        *modifier, node("target", *binding(bound), name("Input")),
        *(clause.tree for clause in clauses),
    )
    if kind == "update":
        value = field(bound, "label", "label_value")
        assignments = [node("assign", name("label"), value.tree)]
        source += f" set label = {value.source}"
        if mode == "just_one":
            source += ", rank = replacement"
            assignments.append(node("assign", name("rank"), variable("replacement")))
        return Fragment(source + ";", node("update", *children, node("set", *assignments)))
    return Fragment(source + ";", node("delete", *children))


def let_binding(label, expression):
    return Fragment(
        f"let {label} = {expression.source};", node("let", name(label), expression.tree),
    )


def proc_document(statements):
    body = "\n".join(f"  {statement.source}" for statement in statements)
    source = f"proc probe() {{\n{body}\n}}\n"
    tree = node(
        "proc", name("probe"), node("parameters"),
        node("block", *(statement.tree for statement in statements)),
    )
    return Fragment(source, tree)


def query_document(expression):
    source = f"query probe() -> seq<i64> {{\n  {expression.source}\n}}\n"
    tree = node(
        "query", name("probe"), node("parameters"),
        node("result", node("seq-type", node("named-type", name("i64")))),
        node("body", expression.tree),
    )
    return Fragment(source, tree)


CARDINALITIES = (None, "maybe_one", "just_one", "at_least_one")
ORDER_VARIANTS = (
    ("single_asc", ("asc",)),
    ("single_desc", ("desc",)),
    ("asc_asc", ("asc", "asc")),
    ("asc_desc", ("asc", "desc")),
    ("desc_asc", ("desc", "asc")),
    ("desc_desc", ("desc", "desc")),
    ("three_keys", ("desc", "asc", "desc")),
)
PRODUCTIONS = ("from", "bulk", "update", "delete")


def cases():
    for bound, kind in product((False, True), PRODUCTIONS):
        target = "bound" if bound else "bare"
        available = clause_options(bound)
        for mask in product((False, True), repeat=len(available)):
            enabled = [option for pick, option in zip(mask, available) if pick]
            pattern = "-".join(label for label, _ in enabled) or "none"
            clauses = [clause for _, clause in enabled]
            fragment = operation(kind, bound, clauses)
            document = query_document(fragment) if kind == "from" else proc_document([fragment])
            yield f"{kind}-{target}-{pattern}", document

        statements = []
        for label, directions in ORDER_VARIANTS:
            fragment = operation(kind, bound, [order_clause(bound, directions)])
            if kind == "from":
                fragment = let_binding(f"sorted_{label}", fragment)
            statements.append(fragment)
        yield f"{kind}-{target}-directions", proc_document(statements)

        all_clauses = [clause for _, clause in available]
        if kind in ("update", "delete"):
            statements = [operation(kind, bound, all_clauses, mode) for mode in CARDINALITIES]
            yield f"{kind}-{target}-cardinalities", proc_document(statements)
        if kind == "from":
            source = from_source(bound, all_clauses)
            terminals = [
                ("selected_" + (mode or "all"), select_terminal(bound, mode))
                for mode in (*CARDINALITIES, "first", "last")
            ]
            terminals += [
                ("taken_" + (mode or "all"), take_terminal(mode)) for mode in CARDINALITIES
            ]
            terminals += [
                ("has_rows", Fragment("exists", node("exists"))),
                ("row_count", Fragment("count", node("count"))),
                ("inserted", insert_terminal(bound)),
            ]
            statements = [
                let_binding(label, pipeline(source, terminal))
                for label, terminal in terminals
            ]
            yield f"{kind}-{target}-terminals", proc_document(statements)


def render(tree, depth=0):
    indent = "    " * depth
    line = indent + tree.tag
    if tree.argument is not None:
        line += " " + json.dumps(tree.argument, ensure_ascii=False)
    if not tree.children:
        return line + "\n"
    children = "".join(render(child, depth + 1) for child in tree.children)
    return line + " {\n" + children + indent + "}\n"


def expected_files():
    files = {}
    for basename, document in cases():
        files[basename + ".schemaforge"] = "dialect 1;\nschema combinations;\n\n" + document.source
        tree = node("document", atom("dialect", 1), node("schema", name("combinations"), document.tree))
        files[basename + ".ast.kdl"] = render(tree)
    return files


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--check", action="store_true", help="verify the checked-in matrix")
    check = args.parse_args().check
    output = Path(__file__).resolve().with_name("matrix")
    files = expected_files()
    if check:
        actual = {path.name for path in output.glob("*") if path.is_file()}
        differences = sorted(actual.symmetric_difference(files))
        for filename in sorted(actual.intersection(files)):
            if (output / filename).read_bytes() != files[filename].encode("utf-8"):
                differences.append(filename)
        if differences:
            args.exit(
                1,
                "Missing, unexpected, or changed matrix files:\n"
                + "\n".join(differences) + "\n",
            )
        print(f"Verified {len(files) // 2} generated fixture pairs.")
        return

    output.mkdir(exist_ok=True)
    for filename, contents in files.items():
        (output / filename).write_bytes(contents.encode("utf-8"))
    print(f"Wrote {len(files) // 2} fixture pairs to {output}.")


if __name__ == "__main__":
    main()
