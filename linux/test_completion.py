"""Run with: python3 -m unittest discover linux"""

import unittest

from completion import complete, typed_sources


def labels(query, values=(), attributes=("status", "due"), cursor=None):
    found = complete(query, len(query) if cursor is None else cursor, list(attributes))
    return [s.label for s in found.suggestions(list(values))] if found else None


class CompletionTest(unittest.TestCase):
    def test_words_are_not_completed(self):
        for query in ("", "word", "std::x", "http://x", "#tag ", '"status:x"', "m"):
            self.assertIsNone(labels(query), query)

    def test_tags_start_with_the_text_or_have_a_word_that_does(self):
        self.assertEqual(labels("a #pro", ["my_project", "project", "approval"]), ["#project", "#my_project"])

    def test_the_word_at_the_cursor_is_replaced(self):
        found = complete("x #ab y", 4, [])
        self.assertEqual((found.start, found.end, found.typed), (3, 5, "ab"))

    def test_notes(self):
        found = complete("@An", 3, []).suggestions(["Anna B", "https://an", "#an", "_an"])
        self.assertEqual([(s.text, s.label) for s in found], [("[[Anna B]]", "Anna B")])

    def test_names(self):
        self.assertEqual(labels(":st", ["status", "2nd st"]), ["status:"])
        self.assertEqual(labels("mod"), ["modified:"])
        self.assertFalse(complete("mod", 3, []).sure)

    def test_values(self):
        self.assertEqual(labels("Status:open,in", ["In Progress", "done", "in, out"]), ["In_Progress"])
        self.assertEqual(complete("status:open,in", 14, ["status"]).typed, "in")
        self.assertEqual(labels("in:ji", ["notes", "jira"]), ["jira"])

    def test_typed_sources(self):
        self.assertEqual(typed_sources("in:mail from:c"), "mail")
        self.assertEqual(typed_sources("a in:mail,jira in:x main:y in:"), "mail,jira,x")
        self.assertEqual(typed_sources("from:c"), "")

    def test_times(self):
        self.assertEqual(labels("modified:last", attributes=["modified"]), ["last_week", "last_month", "last_year"])
        self.assertEqual(labels("due:<3", ["2026-01-01"]), ["<3d", "<3w", "<3m", "<3y", "<3h"])
        found = complete("due:>3", 6, ["due"]).suggestions(["2026-01-01"])
        self.assertEqual(found[0].detail, "more than 3 days ago")


if __name__ == "__main__":
    unittest.main()
