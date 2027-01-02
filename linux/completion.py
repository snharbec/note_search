"""Completes the filter at the cursor, with the same rules as the web page and
macos/Completion.swift."""

import re
from dataclasses import dataclass

FILE_TIMES = ["modified", "created", "updated"]
COMMON = {
    "created:": "when it was created",
    "in:": "data source",
    "modified:": "when it was changed",
    "type:": "type of file",
}
TIMES = [
    ("<1d", "in the last 24 hours"), ("<7d", "in the last 7 days"), ("<1m", "in the last month"),
    ("<1y", "in the last year"), ("today", ""), ("yesterday", ""), ("this_week", "since Monday"),
    ("last_week", ""), ("this_month", ""), ("last_month", ""), ("last_year", ""),
    (">1y", "more than a year ago"),
]
UNITS = [("d", "days"), ("w", "weeks"), ("m", "months"), ("y", "years"), ("h", "hours")]


@dataclass(frozen=True)
class Suggestion:
    text: str  # what replaces the typed part
    label: str
    detail: str = ""


@dataclass(frozen=True)
class Completion:
    """The part of a query that can be completed."""

    kind: str  # tag, note, source, name or value
    start: int
    end: int
    typed: str
    name: str = ""  # the attribute of a value
    sure: bool = True  # False for a name that may just be a word

    def suggestions(self, values):
        """`values` are the tags, notes, sources, names or values to choose from."""
        if self.kind == "tag":
            return [Suggestion(v, f"#{v}") for v in matching(values, self.typed)]
        if self.kind == "note":
            # Only names of notes, not web addresses, places in a page or code.
            names = [v for v in values if re.match(r"[^\W_]", v) and not re.match(r"\w+:", v)]
            return [Suggestion(f"[[{v}]]", v) for v in matching(names, self.typed)]
        if self.kind == "source":
            return [Suggestion(v, v) for v in matching(values, self.typed)]
        if self.kind == "name":
            if self.sure:
                names = [f"{v}:" for v in values if re.fullmatch(r"[^\W\d][\w.\-]*", v)]
                found = matching(names, self.typed[1:])
            else:
                found = matching(COMMON, self.typed)
            return [Suggestion(v, v, COMMON.get(v, "")) for v in found]
        dates = sum(bool(re.match(r"\d{4}-\d\d-\d\d", v)) for v in values)
        if self.name in FILE_TIMES or dates * 2 > len(values):
            return self._times()
        # A space or comma would end the value.
        usable = [re.sub(r"\s+", "_", v) for v in values if len(v) <= 60 and not re.search(r'[,#()"]', v)]
        return [Suggestion(v, v) for v in matching(usable, self.typed)]

    def _times(self):
        if number := re.fullmatch(r"([<>]=?)?([0-9]{1,3})", self.typed):
            older = (number[1] or "").startswith(">")
            return [
                Suggestion(self.typed + unit, self.typed + unit,
                           f"more than {number[2]} {name} ago" if older else f"in the last {number[2]} {name}")
                for unit, name in UNITS
            ]
        return [Suggestion(t, t, detail) for t, detail in TIMES if t.startswith(self.typed.lower())]


def typed_sources(query):
    """The sources typed with `in:`, separated by commas."""
    return ",".join(re.findall(r"(?:^|\s)in:(\S+)", query))


def complete(query, cursor, attributes):
    """The Completion at `cursor`, or None. `attributes` are all known names, so
    that `std::x` stays text."""
    start = end = cursor
    while start > 0 and not query[start - 1].isspace():
        start -= 1
    while end < len(query) and not query[end].isspace():
        end += 1
    word = query[start:end]

    skip, name, sure = 0, "", True
    if name := _attribute(word, [*attributes, "in"]):
        kind = "source" if name == "in" else "value"
        skip = max(word.index(":"), word.rfind(",")) + 1
    elif word.startswith(("#", "@")):
        kind = "tag" if word[0] == "#" else "note"
        skip = 1
    elif word.startswith(":"):
        kind = "name"
    elif len(word) > 1 and any(common.startswith(word) for common in COMMON):
        kind, sure = "name", False
    else:
        return None
    return Completion(kind, start + skip, end, query[start + skip:end], name, sure)


def _attribute(word, names):
    match = re.fullmatch(r'([^:"]+):(?![:/]).*', word)
    return next((n for n in names if n.lower() == match[1].lower()), "") if match else ""


def matching(values, typed):
    """Values that start with what was typed, then those with a word that does.
    Spaces and underscores are the same."""
    def plain(text):
        return text.lower().replace("_", " ")

    wanted = plain(typed)
    if not wanted:
        return list(values)
    first, second = [], []
    for value in values:
        text = plain(value)
        found = text.find(wanted)
        if found == 0:
            first.append(value)
        elif found > 0 and not text[found - 1].isalnum():
            second.append(value)
    return first + second
