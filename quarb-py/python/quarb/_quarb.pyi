"""Type stubs for ``quarb._quarb`` — the PyO3 extension module.

The user-facing API is the ``quarb`` module; ``quarb/__init__.py``
re-exports every name listed below.
"""

import os
from typing import Any, Callable

__version__: str

class Quantity:
    """A value on a dimension: magnitude in the SI-base expansion
    ``unit`` (e.g. ``m``, ``kg*m^2/s^3``), with the authored form
    kept for display (``written``, e.g. ``'42 km'``) when the
    source carried one."""

    magnitude: float
    unit: str
    written: str | None

class Document:
    """A parsed document: parse once with ``loads``/``load``,
    query many times. Query errors raise ``ValueError``. Bound to
    the creating thread."""

    @property
    def format(self) -> str: ...
    def values(self, query: str) -> list[Any]:
        """The query's values, typed: int, float, str, bool, None,
        ``datetime`` (tz-aware), ``timedelta``, ``Quantity``, dict
        for records, list. A node result renders as
        pointer/locator strings."""

    def value(self, query: str) -> Any:
        """At most one value: the typed value, or None when empty.
        More than one raises ``ValueError``."""

    def records(self, query: str) -> list[dict[str, Any]]:
        """Record results as dicts; a non-record value raises
        ``TypeError``."""

    def nodes(self, query: str) -> list[str]:
        """A node result's pointers/locators; a value result
        raises ``TypeError``."""

    def set_names(self, lookup: Callable[[str], Any] | None = None) -> None:
        """The notebook's variables for the document's queries:
        ``lookup(name)`` answers a variable's value and raises
        ``KeyError`` where there is none. A query reads one as
        ``$,name`` wherever the session memory holds no value under
        the name. ``None`` takes the notebook away."""

    def mount_namespace(self, alias: str, module: str) -> None:
        """Mount the module registered as ``module`` in
        ``sys.modules`` as an environment: its functions are the
        commands ``| ALIAS:name``."""

def loads(text: str, format: str) -> Document:
    """Parse ``text`` as ``format`` (``json``, ``yaml``, ``toml``,
    ``csv``, ``tsv``, ``xml``, ``html``, ``markdown``)."""

def load(path: str | os.PathLike[str], format: str | None = None) -> Document:
    """Read and parse the file at ``path``; the format is inferred
    from the extension unless given."""

def run(query: str, input: str, format: str) -> list[str]:
    """Execute ``query`` against ``input`` parsed as ``format``;
    result lines as strings (the qua CLI's rendering). Raises
    ``ValueError`` on parse or execution errors."""

def run_file(query: str, path: str | os.PathLike[str]) -> list[str]:
    """Execute ``query`` against the file at ``path``, inferring
    the format from the extension; result lines as strings."""

def open(path: str, graft: bool = False, no_graft: bool = False) -> Document:
    """Open path with the adapter its kind calls for (dirs, SQLite,
    kaiv, git:PATH, archives, XLSX, source code); text formats fall
    back to load(). ``graft=True`` grafts a directory's parseable
    leaves as subtrees; ``no_graft=True`` holds every boundary
    opaque."""
    ...

def translate(source: str, lang: str) -> str:
    """Translate a jq / xpath / sql query into Quarb text."""
    ...

def mount(paths: list[str], graft: bool = False, no_graft: bool = False) -> Document:
    """Mount several sources under one root so a single query joins
    across them; a single path just opens. ``graft`` and ``no_graft``
    as open() takes them."""
    ...

def highlight(query: str) -> str:
    """The query with ANSI syntax-highlighting escapes."""
    ...

def resolve_previous_line(line: str, labels: list[int]) -> str | None:
    """Resolve the previous-line forms (``&_``, ``&-N``, ``(=_)``,
    ``(=-N)``) of ``line`` against the session's labels, oldest
    first; None when the line holds none, ValueError when a form
    reaches before the first labelled line."""
    ...

def parse_defs(text: str) -> None:
    """Validate ``text`` as a definitions file (``def``/``macro``
    statements, ``#`` line comments); raises ValueError on the
    first malformed statement."""
    ...
