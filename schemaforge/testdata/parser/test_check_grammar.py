import unittest

from check_grammar import Grammar, GrammarError, repository_grammar


class GrammarTests(unittest.TestCase):
    def test_counts_competing_owners_of_the_trailing_comma(self):
        grammar = Grammar("""
            document = "table", identifier, "{", member, { ",", member }, [ "," ], "}" ;
            member = "unique", identifier, { ",", identifier }, [ "," ] ;
        """)
        self.assertEqual(grammar.recognize(b"table T { unique foo, bar }").count, 1)
        ambiguous = grammar.recognize(b"table T { unique foo, bar, }")
        self.assertEqual(ambiguous.count, 2)
        self.assertIn("ambiguous", ambiguous.detail)
        self.assertEqual(grammar.recognize(b"table T { unique foo,, bar }").count, 0)

    def test_rejects_undefined_productions(self):
        with self.assertRaisesRegex(GrammarError, "undefined productions: missing"):
            Grammar('document = missing ;')

    def test_rejects_a_nullable_repetition(self):
        grammar = Grammar('document = { [ "x" ] } ;')
        with self.assertRaisesRegex(GrammarError, "repeated EBNF term matched empty input"):
            grammar.recognize(b"")

    def test_uses_the_longest_symbol_from_the_grammar(self):
        grammar = Grammar('document = ">", "=" ; compound = ">=" ;')
        self.assertEqual(grammar.recognize(b"> =").count, 1)
        self.assertEqual(grammar.recognize(b">=").count, 0)
        self.assertEqual(grammar.recognize(b">=", start="compound").count, 1)

    def test_allows_lone_carriage_return_in_a_comment(self):
        grammar = Grammar('document = "schema", identifier, ";" ;')
        self.assertEqual(grammar.recognize(b"// before\rafter\nschema t;").count, 1)
        self.assertEqual(grammar.recognize(b"schema\rt;").count, 0)

    def test_unsupported_dialect_mentions_both_versions(self):
        grammar = repository_grammar()
        rejected = grammar.recognize(b"dialect 2; schema t;")
        self.assertEqual(rejected.count, 0)
        self.assertIn("found '2'; expected '1'", rejected.detail)


if __name__ == "__main__":
    unittest.main()
