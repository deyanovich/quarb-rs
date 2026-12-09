"""The PyPI ``quai`` (the ``quai-py`` directory beside this package):
the small prompt in Python over the installed ``quarb``.

No test imported it, so a change of the engine's could break it and
nothing said so: on 0.77.0 no ``def`` line could be added, since the
session validated a definition by running the table before a bare
``/``, which the engine refuses now (the root alone is the anchor
``^``). Every ``def`` answered that parse error, and a line that
applied the fragment an unknown one. Found by lang on 2026-12-05
while writing the package's README, whose session defines
``&staff``.

The session's module is read from the source directory, as the
package's own code is pure Python, against the ``quarb`` that the
test environment has installed.
"""

import json
import pathlib
import sys

import pytest

import quarb

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "quai-py"))

from quai.session import Session  # noqa: E402

ORG = {
    "teams": [
        {
            "name": "engine",
            "members": [
                {"name": "ada", "level": "staff"},
                {"name": "bo", "level": "senior"},
            ],
        },
        {
            "name": "docs",
            "members": [
                {"name": "cy", "level": "staff"},
                {"name": "di", "level": "junior"},
            ],
        },
    ]
}


@pytest.fixture
def session(tmp_path):
    path = tmp_path / "org.json"
    path.write_text(json.dumps(ORG))
    return Session(quarb.load(str(path)))


def test_a_line_takes_a_label_that_a_later_line_continues(session):
    walk = "/teams/*/members/*"
    out = session.eval(walk)
    assert len(out) == 4
    assert session.commit(walk, out)
    assert session.eval("&1::name") == ["ada", "bo", "cy", "di"]
    assert session.eval("&1 @| count") == [4]


def test_a_definition_is_added_and_applied(session):
    walk = "/teams/*/members/*"
    session.commit(walk, session.eval(walk))
    session.add_def("def &staff: [::level = 'staff'];")
    assert "def &staff: [::level = 'staff'];" in session.history()
    assert session.eval("&1&staff::name") == ["ada", "cy"]


def test_a_malformed_definition_is_refused_and_leaves_the_table(session):
    session.add_def("def &staff: [::level = 'staff'];")
    before = session.history()
    with pytest.raises(ValueError, match="parse error"):
        session.add_def("def &bad: [::level = ;")
    assert session.history() == before
    # the table still reads
    assert session.eval("/teams/*/members/*&staff::name") == ["ada", "cy"]
