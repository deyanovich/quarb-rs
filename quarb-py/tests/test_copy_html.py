"""``| copy`` in a notebook cell: the copied text is data in the page.

The text stands once in the cell's HTML, as the value of the
button's ``data-text`` attribute, and neither the button's handler
nor the script holds a character of it. Through 0.79.0 it stood in
both as a JavaScript string, escaped for neither: a text with a
double quote ended the attribute, and a text that held
``</script>`` wrote markup of its own into the notebook's page (the
review of 2026-12-17, front ends B1).

Nothing here runs a query and nothing touches a clipboard: the
function builds a text, and the test reads it as a browser would.
"""

import re
from html.parser import HTMLParser

from quarb.session import _copy_html


class _Page(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.tags = []
        self.button = {}

    def handle_starttag(self, tag, attrs):
        self.tags.append(tag)
        if tag == "button":
            self.button = dict(attrs)


TEXTS = [
    "Iliad",
    'say "hi" & <b>',
    "</script><svg onload=alert(1)>",
    "a b' onmouseover='x",
    "line one\nline two\ttab\r\nend",
    "Ἀχιλλεύς &amp; &#10;",
]


def test_the_copied_text_is_data_and_nothing_else():
    for text in TEXTS:
        page = _Page()
        out = _copy_html(text, [])
        page.feed(out)
        # the seven tags the function writes, and no other
        assert page.tags == [
            "style", "div", "button", "span", "b", "span", "script",
        ], text
        # the text comes back to its last character
        assert page.button["data-text"] == text
        assert set(page.button) == {"id", "data-text", "onclick", "style"}, text
        assert (
            page.button["onclick"]
            == "navigator.clipboard.writeText(this.dataset.text)"
        )
        script = out[out.index("<script>"):out.index("</script>")]
        assert re.fullmatch(
            r"<script>try\{navigator\.clipboard\.writeText\("
            r'document\.getElementById\("quarb-copy-[0-9a-f]{32}"\)'
            r"\.dataset\.text\);\}catch\(e\)\{\}",
            script,
        ), script
