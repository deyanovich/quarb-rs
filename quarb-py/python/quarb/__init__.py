"""quarb — structure-aware queries over text formats.

Python bindings for the Quarb query engine. Quarb reads structured
text as an *arbor* (a tree-spanned graph) and runs one query
language over all of it — generalizing what XPath does for XML and
jq does for JSON to JSON, YAML, TOML, CSV/TSV, XML, HTML, and
Markdown alike.

Docs: https://quarb.org/  ·  Playground: https://demo.quarb.org/

Quick start::

    import quarb

    doc = quarb.loads('''{
      "books": [
        {"title": "Anna Karenina", "price": 22.5},
        {"title": "Iliad", "price": 9.99}
      ]
    }''', "json")

    doc.values('/books/*/title::')        # ['Anna Karenina', 'Iliad']
    doc.values('/books/*/price::')        # [22.5, 9.99] — floats
    doc.value('/books/*/price:: @| mean') # 16.245
    doc.records('/books/* | %(t = /title::)')
    #                                # [{'t': 'Anna Karenina'}, {'t': 'Iliad'}]

``loads(text, format)`` / ``load(path)`` parse once into a
:class:`Document`, queried many times; results come back *typed* —
ints, floats, ``datetime``, ``timedelta``, :class:`Quantity`,
dicts for records, ``None`` for null. ``run`` / ``run_file`` are
the low-level layer: result lines as strings, exactly as the
``qua`` CLI renders them. Errors raise ``ValueError`` with the
engine's message.

``doc.plan(query)`` prices a query before it runs: the static plan
as a kaiv payload (per step, the nodes and bytes it may reach as
ranges), and ``budget="nodes=1M,bytes=2GiB"`` on ``values`` /
``value`` / ``records`` / ``nodes`` refuses a query whose plan
passes the bound before anything is read (``strict`` refuses an
unknown estimate too) — the ``qua --plan`` / ``--budget`` pair.

A query whose closing command is ``@| pretty`` has a second form:
``doc.table(query)`` returns ``(rows, text, html)`` — the rows as
typed values, the text table as ``qua`` prints it, and the HTML
grid every browser host renders, dressed with ``quarb.TABLE_CSS``.
In a notebook the :class:`quarb.QuarbResult` of such a query
displays as that grid; everything else displays as text.

``quarb.open(path)`` dispatches on the path's kind — directories
(``graft=True`` grafts parseable leaves), SQLite, kaiv/daiv
(typed units, instants, durations), git repositories (``git:PATH``),
archives, XLSX workbooks, and source files — and
``quarb.translate(src, "jq"|"xpath"|"sql")`` turns queries you
already have into Quarb text.

The ``qua`` console command installed with this package runs one
query over one input: standard input as JSON unless ``--format``
names another notation, a path as ``quarb.open`` opens it. The full
CLI (several mounts, the networked adapters, mail, every flag) is
the Rust binary: ``cargo install qua``.
"""

from . import _quarb as _ext

__version__ = _ext.__version__

# The pythonic layer: parse once, query many, typed results.
Document = _ext.Document
Quantity = _ext.Quantity
# (a table of an answer: a list of its rows that knows its columns)
Table = _ext.Table
load = _ext.load
loads = _ext.loads
open = _ext.open
mount = _ext.mount
translate = _ext.translate
highlight = _ext.highlight
closes_with_table = _ext.closes_with_table
closes_with_drawing = _ext.closes_with_drawing
TABLE_CSS = _ext.TABLE_CSS
rich_css = _ext.rich_css
diagnostics_html = _ext.diagnostics_html
parse_defs = _ext.parse_defs
defs_only = _ext.defs_only
# (the session's own: `&_` / `&-N` resolved to a cell's label)
resolve_previous_line = _ext.resolve_previous_line
man = _ext.man
# (the session's own: a closing `| copy` taken off a cell's query)
take_copy = _ext.take_copy
# (the session's own: what a mount line does to its sources, the one
# document over them, a mount statement's strings)
_session_mount = _ext._session_mount
_session_document = _ext._session_document
_mount_statements = _ext._mount_statements
_quai_blocks = _ext._quai_blocks
_model_cell_statements = _ext._model_cell_statements
_model_cell = _ext._model_cell
_opens_model_cell = _ext._opens_model_cell
_session_unmount = _ext._session_unmount

# The string-faithful layer: the qua CLI's exact rendering.
run = _ext.run
run_file = _ext.run_file

__all__ = [
    "open",
    "mount",
    "translate",
    "highlight",
    "parse_defs",
    "defs_only",
    "man",
    "__version__",
    "Document",
    "Quantity",
    "Table",
    "load",
    "loads",
    "run",
    "run_file",
]
