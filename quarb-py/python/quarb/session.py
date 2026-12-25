"""Session state shared by the IPython magics and the Quarb kernel.

A :class:`Session` holds named mounted documents (in-process, via
:func:`quarb.open`) and optional *resident* targets — file sets
served by a ``qua --resident`` daemon for arbors too large to
rebuild per notebook (the CLI's own client logic handles daemon
spawn/reuse; Python just runs ``qua``).

:class:`QuarbResult` is the display side: a result closing in
``@| pretty`` renders as an HTML table (a table value as its grid
on its own), everything iterates as typed values, and pandas is
two properties away.
"""

from __future__ import annotations

import builtins
import json
import re
import shlex
import subprocess
import sys
import types

from . import (
    TABLE_CSS,
    Document,
    Quantity,
    Table,
    closes_with_table as _closes_with_table,
    closes_with_drawing as _closes_with_drawing,
    diagnostics_html as _diagnostics_html_ext,
    rich_css as _rich_css_ext,
    take_copy as _take_copy,
    _model_cell,
    _mount_statements,
    _opens_model_cell,
    _session_document,
    _session_mount,
    _session_unmount,
    defs_only as _defs_only,
    parse_defs as _parse_defs,
    resolve_previous_line as _resolve_previous_line,
)


class QuarbResult:
    """A query result that displays well and converts willingly.

    The rule every browser host follows holds here too: a result
    whose closing command is ``@| pretty`` renders as the engine's
    HTML grid (``html``, dressed with ``quarb.TABLE_CSS``), and
    everything else stays text — the notebook's rich display
    switches on the same condition, no toggle. ``text`` is the
    table as ``qua`` prints it.
    """

    def __init__(self, values, records, html=None, text=None, diagnostics=None, copy=None):
        self.values = values
        self._records = records
        #: The table, where the result is one table (``… | #``, ``@|
        #: #(…)``): its rows, which know their columns and their
        #: index (:class:`quarb.Table`). ``records`` are then its
        #: rows and ``df`` the frame it is.
        self.table = _lone_table(values)
        if self.table is not None and not records:
            self._records = [r for r in self.table if isinstance(r, dict)]
        self.html = html
        self.text = text
        #: The diagnostics the run raised beside its result (spec:
        #: Diagnostics): dicts with ``severity``, ``code``, ``site``
        #: and ``message``, in raising order. An error is the
        #: exception the run raised instead.
        self.diagnostics = list(diagnostics or [])
        #: ``| copy`` (spec: The clipboard): the rendering's name when
        #: the query asked for its output on the clipboard instead of
        #: the screen; the cell then shows the diagnostic alone.
        self.copy = copy

    def copied_text(self) -> str:
        """The output exactly as it would have printed, what ``| copy``
        puts on the clipboard."""
        return self.text if self.text is not None else "\n".join(str(v) for v in self.values)

    @property
    def records(self):
        return self._records

    def __iter__(self):
        return iter(self.values)

    def __len__(self):
        return len(self.values)

    def __repr__(self):
        if self.copy is not None:
            # the output went to the clipboard: its stand-in is the
            # diagnostic, shown whatever the level
            return "\n".join(_diag_line(d) for d in self.diagnostics
                             if d["code"] == "COPIED" or d["severity"] in ("warning", "error"))
        text = self.text if self.text is not None else "\n".join(str(v) for v in self.values)
        shown = [d for d in self.diagnostics if d["severity"] in ("warning", "error")]
        if shown:
            text += "\n" + "\n".join(_diag_line(d) for d in shown)
        return text

    def _repr_html_(self):
        # A result closing in ``@| pretty`` or in a drawing
        # (``@| tree``, ``@| histogram``) has a rich form; the
        # stylesheet is sent with it, so a saved notebook keeps the
        # grid and the drawing dressed. The diagnostics follow the
        # answer: a warning in yellow, the infos (and debug notes)
        # behind a small button that expands them.
        if self.copy is not None:
            return _copy_html(self.copied_text(), self.diagnostics)
        if self.html is None and not self.diagnostics:
            return None
        body = self.html if self.html is not None else (
            "<pre style=\"margin:0\">" + _escape(repr(self) if not self.diagnostics else (
                self.text if self.text is not None else "\n".join(str(v) for v in self.values))) + "</pre>"
        )
        return f"<style>{_rich_css()}</style>\n{body}{_diagnostics_html(self.diagnostics)}"

    @property
    def df(self):
        """The result as a DataFrame: a table as the frame it is, its
        rows and its columns (an indexed table's labels the frame's
        index); a stream of records one row a record; any other
        result one column, ``value``."""
        return self._frame(lambda v: v)

    def df_magnitudes(self):
        """The DataFrame with quantities reduced to base magnitudes."""
        return self._frame(lambda v: v.magnitude if isinstance(v, Quantity) else v)

    def _frame(self, cell):
        import pandas as pd

        table = self.table
        if table is not None:
            # A table answered one value, the list of its rows, and
            # the frame was one cell that held them (the user's
            # ruling of 2026-12-01: "that's not the expected
            # behavior").
            columns = list(table.columns) if table.columns else None
            rows = list(table)
            if columns is not None or (rows and all(isinstance(r, dict) for r in rows)):
                # records: a header's columns in its order (an empty
                # table keeps them); a header with levels gives none,
                # and its rows carry the names
                frame = pd.DataFrame(
                    [{k: cell(v) for k, v in r.items()} for r in rows],
                    columns=columns,
                )
                if columns and table.index:
                    # the table's index is the frame's (the user's
                    # ruling of 2026-12-02), a composite index its
                    # levels
                    frame = frame.set_index(columns[: table.index])
                return frame
            # no header: the rows are lists (a sample's are its values)
            return pd.DataFrame(
                [[cell(v) for v in r] if isinstance(r, list) else [cell(r)] for r in rows]
            )
        if self._records:
            return pd.DataFrame(
                [{k: cell(v) for k, v in r.items()} for r in self._records]
            )
        return pd.Series([cell(v) for v in self.values]).to_frame("value")


def _lone_table(values):
    """The table, where a result is one table and nothing else."""
    if len(values) == 1 and isinstance(values[0], Table):
        return values[0]
    return None


def _diag_line(d) -> str:
    return f"{d['severity']} {d['code']} ({d['site']}): {d['message']}"


def _escape(text: str) -> str:
    import html

    return html.escape(text, quote=False)


def _human_size(n: int) -> str:
    if n < 1000:
        return f"{n} B"
    if n < 1_000_000:
        return f"{n / 1000:.1f} KB"
    return f"{n / 1_000_000:.1f} MB"


def _attribute(text: str) -> str:
    """A text as the value of an HTML attribute in double quotes:
    ``&``, ``<``, ``>`` and both quotes escaped, and the line breaks
    and tabs written as character references, so that the browser
    hands the text back to the last character."""
    import html

    return (
        html.escape(text, quote=True)
        .replace("\r", "&#13;")
        .replace("\n", "&#10;")
        .replace("\t", "&#9;")
    )


def _copy_html(text: str, diagnostics) -> str:
    """``| copy`` in a notebook cell: the text goes to the browser's
    clipboard when the cell renders (a trusted notebook runs the
    script), and a button copies it again on a click, which every
    browser allows; the diagnostic stands in the output's place.

    The text is data from the first character to the last: it stands
    ONCE in the page, as the value of the button's ``data-text``
    attribute, escaped for an attribute, and both the button and the
    script read it from there. Neither holds a character of it. (It
    stood in the ``onclick`` attribute and in the script as a
    JavaScript string, escaped for neither: a text with a double
    quote ended the attribute, so the button did nothing for any
    text, and a text that held ``</script>`` ended the script and
    wrote markup of its own into the notebook's page.)"""
    import uuid

    # (the script finds its button by an id made here, of hex digits)
    button = f"quarb-copy-{uuid.uuid4().hex}"
    copied = [d for d in diagnostics if d["code"] == "COPIED"]
    line = _escape(copied[0]["message"]) if copied else "copied"
    return (
        f"<style>{TABLE_CSS}</style>\n"
        f"<div class=\"quarb-copy\" style=\"font:13px/1.4 ui-monospace,monospace\">"
        f"<button id=\"{button}\" data-text=\"{_attribute(text)}\" "
        f"onclick=\"navigator.clipboard.writeText(this.dataset.text)\" "
        f"style=\"margin-right:8px\">copy</button>"
        f"<span style=\"opacity:.8\"><b>COPIED</b> <span style=\"opacity:.7\">(copy)</span> {line}</span>"
        f"</div>\n"
        f"<script>try{{navigator.clipboard.writeText("
        f"document.getElementById(\"{button}\").dataset.text"
        f");}}catch(e){{}}</script>"
        + _diagnostics_html([d for d in diagnostics if d["code"] != "COPIED"])
    )


def _diagnostics_html(diagnostics) -> str:
    """The diagnostics under a result, from the engine's one renderer
    (``quarb.diagnostics_html``): warnings as lines, the infos and
    debug notes behind a ⓘ ``<details>``; shown down to the info level
    in a notebook, where the stylesheet carries the block's rules."""
    tuples = [
        (d["severity"], d["code"], d["site"], d["message"]) for d in diagnostics
    ]
    return _diagnostics_html_ext(tuples, "info")


def _rich_css() -> str:
    """The stylesheet of every rich form (``quarb.rich_css``)."""
    return _rich_css_ext()


_DIAG_LINE = re.compile(r"^(error|warning|info|debug) ([A-Z_]+) \((.*?)\): (.*)$")


def _parse_diag_lines(text: str) -> list[dict]:
    """The diagnostics a ``qua`` client printed on stderr, one per
    line as ``SEVERITY CODE (site): message``."""
    out = []
    for line in text.splitlines():
        m = _DIAG_LINE.match(line.rstrip())
        if m:
            out.append(dict(zip(("severity", "code", "site", "message"), m.groups())))
    return out


def _diags_of(doc: Document) -> list[dict]:
    return [
        dict(zip(("severity", "code", "site", "message"), d))
        for d in doc.diagnostics()
    ]


def _result(doc: Document, query: str) -> QuarbResult:
    # ``| copy`` comes off the end (spec: The clipboard): the result
    # is built as it would have printed, then handed to the clipboard
    taken = _take_copy(query)
    if taken is not None:
        rest, rendering = taken
        result = _result(doc, rest)
        result.copy = rendering
        size = len(result.copied_text().encode("utf-8"))
        result.diagnostics.append({
            "severity": "info",
            "code": "COPIED",
            "site": "copy",
            "message": f"copied {_human_size(size)} as {rendering}",
        })
        return result
    # the rendering rule (2026-11-09), one implementation in the
    # engine: the values, the text form a ``@| pretty`` closing draws,
    # and the rich HTML form the session's ``--pretty`` setting allows
    # (a table value as its grid, a record stream under ``@| pretty``
    # as the grid, a drawing as its HTML); None keeps the text
    values, text, html = doc.run_rich(query)
    diags = _diags_of(doc)
    if text is not None:
        records = [r for r in values if isinstance(r, dict)]
        return QuarbResult(values, records, html=html, text=text, diagnostics=diags)
    if html is not None and _closes_with_drawing(query):
        text = "\n".join(str(v) for v in values)
        return QuarbResult(values, [], html=html, text=text, diagnostics=diags)
    if values and isinstance(values[0], dict):
        return QuarbResult(values, values, html=html, diagnostics=diags)
    return QuarbResult(values, [], html=html, diagnostics=diags)


def _lines_result(lines: list[str]) -> QuarbResult:
    """Wrap rendered CLI output: JSONL lines parse into records."""
    records = []
    for line in lines:
        line = line.strip()
        if line.startswith("{") and line.endswith("}"):
            try:
                records.append(json.loads(line))
                continue
            except ValueError:
                pass
        records = []
        break
    else:
        if records and len(records) == len([l for l in lines if l.strip()]):
            return QuarbResult(records, records)
    return QuarbResult(lines, [])


class Names:
    """A notebook's variables as the names a query reads with ``$,x``.

    A Python variable is read as ``$,x`` unless a pushed name
    shadows it. The engine asks only
    where the session memory holds no value under the name, and asks
    when the query reads it, so the value is the variable's as it
    stands. A missing variable is a ``KeyError``; any other exception
    is the refusal's sentence.

    An earlier result of a ``%quarb`` cell crosses as a session push
    files it: one value as itself, several as their list. The table
    of outputs itself (``Out``) is refused toward ``$,_5``: it is
    keyed by cell number, and a bracket after a session read is an
    ordinal, so ``$,Out[5]`` would be the fifth output and not the
    output of cell 5.
    """

    def __init__(self, namespace):
        self.namespace = namespace

    def __call__(self, name: str):
        value = self.namespace[name]
        outputs = self.namespace.get("Out")
        if isinstance(outputs, dict) and value is outputs:
            raise ValueError(
                f"'$,{name}' is the notebook's table of outputs, keyed by cell "
                "number, where a bracket after a session read is an ordinal: "
                "the output of cell 5 is '$,_5', the last one '$,_'"
            )
        if isinstance(value, QuarbResult):
            values = list(value.values)
            return values[0] if len(values) == 1 else values
        return value


class Namespace(types.ModuleType):
    """A notebook's namespace as the module the engine walks for ``py:``.

    A name is looked for in the namespace and then among Python's
    builtins, as a cell resolves one: ``| py:shout`` is the notebook's
    function, ``| py:len`` the builtin where the notebook has no
    ``len`` of its own. The callee is the object itself either way,
    so one reading of its signature serves both.
    """

    def __init__(self, name: str, namespace):
        super().__init__(name)
        self.__dict__["_quarb_namespace"] = namespace

    def __getattr__(self, name: str):
        # reached only where the module's own few attributes
        # (__name__, __doc__, ...) do not answer
        try:
            return self.__dict__["_quarb_namespace"][name]
        except KeyError:
            pass
        try:
            return getattr(builtins, name)
        except AttributeError:
            raise AttributeError(name) from None

    def __dir__(self):
        return sorted({*self.__dict__["_quarb_namespace"], *dir(builtins)})


class Session:
    """One session, as quai holds one: a set of sources under one
    root and one memory. Resident
    target sets stand beside it, each under a name of its own.

    The sources are one **apex mount**, a source with no name whose
    root is the session's root, or **named mounts**, each a child of
    the one root. A mount over an apex mount drops it, with a
    warning; named mounts add up; a mount under a name that stands
    takes that mount's place. (Each mount line opened a document of
    its own, and a cell chose among them by name.)
    """

    def __init__(self, qua: str = "qua"):
        # The one document over the session's sources; None until a
        # source is mounted.
        self.doc: Document | None = None
        # What stands: (name, target), the name None for an apex
        # mount.
        self.sources: list[tuple[str | None, str]] = []
        # The graft flags of the mount lines (`--graft`, `--no-graft`).
        self.flags: tuple[bool, bool] = (False, False)
        # The model cells the session took, as written and in order:
        # their declarations lie over the sources, every time the
        # document is built (`model_cell`).
        self.model_cells: list[str] = []
        # The notebook the session stands in (`stand_in`): its
        # variables, read as `$,name`, and its namespace as the
        # environment `py` (`| py:shout`). None outside one. A
        # resident target set is served by another process and sees
        # neither.
        self.names: Names | None = None
        self.namespace: tuple[str, str] | None = None
        self.resident: dict[str, list[str]] = {}
        # A resident target set chosen as the default (`connect`,
        # `use`); None: the session's own sources.
        self.default: str | None = None
        self.qua = qua
        # The session's fragment table as definition text, prepended
        # to every query so `&name` refs resolve across cells — the
        # same text-level mechanism quai uses for its `&N` history.
        self.defs_text = ""
        # The cells that ran, as fragments under their labels
        # (`def &7: … ;`), prepended like the table above: `&7` is
        # the query of the cell labelled 7, `&_` the last of them,
        # `&-N` the N-th back (ruling 2026-11-11). The notebook
        # kernel labels a cell by its execution count, and so do the
        # IPython magics (ruling 2026-12-01).
        self.labels: list[int] = []
        self._fragments: list[str] = []
        self.history_text = ""

    # -- the notebook ----------------------------------------------
    def stand_in(self, module, alias: str = "py") -> None:
        """Stand in a notebook: ``module`` is the module whose
        dictionary the cells write (IPython's ``user_module``).

        Its variables are then read as ``$,name`` and its functions
        are the commands ``| py:name``, whatever is mounted before
        or after.
        """
        # The engine reaches a module by its name in sys.modules;
        # the notebook's is `__main__` there or is not there at all,
        # so a module that looks names up in the notebook's
        # dictionary, and then among the builtins, is registered
        # under a name of the session's own.
        registered = f"quarb_notebook_{id(module):x}"
        sys.modules[registered] = Namespace(registered, module.__dict__)
        self.names = Names(module.__dict__)
        self.namespace = (alias, registered)
        if self.doc is not None:
            self._adopt(self.doc)

    def _adopt(self, doc: Document) -> Document:
        """Give a document what the notebook hosts."""
        if self.names is not None:
            doc.set_names(self.names)
        if self.namespace is not None:
            doc.mount_namespace(*self.namespace)
        return doc

    # -- the cells that ran --------------------------------------
    def resolve_previous(self, query: str) -> str:
        """`query` with `&_` / `&-N` (and `(=_)` / `(=-N)`) written
        as the labels they name; raises ValueError where a form
        reaches before the first labelled cell."""
        resolved = _resolve_previous_line(query, self.labels)
        return query if resolved is None else resolved

    def remember(self, label: int, query: str, replace: bool = False) -> bool:
        """Keep a query that ran as the fragment `&label`.

        False, and nothing kept, where the query cannot stand as a
        fragment's body (it carries definitions of its own) or the
        label is not past the last one: such a cell has no label,
        and `&_` skips it.

        Under `replace` the last label given again takes the new
        query: several `%quarb` lines of one notebook cell share its
        number, and the cell's fragment is the last of them that ran
        (the value `Out[N]` holds). A query that names its own label
        (`&_ | count` on a later line of the cell) leaves the earlier
        one standing: a fragment cannot be made of itself.
        """
        again = replace and bool(self.labels) and label == self.labels[-1]
        if self.labels and label <= self.labels[-1] and not again:
            return False
        import re

        if again and re.search(rf"&{label}(?!\d)", query):
            return False
        kept = self._fragments[:-1] if again else self._fragments
        fragments = [*kept, f"def &{label}: {query.strip()} ;\n"]
        candidate = "".join(fragments)
        try:
            _parse_defs(f"{self.defs_text}{candidate}")
        except ValueError:
            return False
        self._fragments = fragments
        self.history_text = candidate
        if not again:
            self.labels.append(label)
        return True

    # -- definitions ---------------------------------------------
    @staticmethod
    def is_defs(text: str) -> bool:
        """Whether `text` is definitions and nothing else.

        A cell whose statements are all `def`/`macro` (comment lines
        aside) extends the session table; a cell that carries a
        query after its definitions runs as a query, which reads the
        leading definitions itself. A cell that is definitions-shaped
        but holds a malformed definition raises that parse error
        here, instead of running as a query and reporting the query
        lexer's confusion (a `#` comment holding an apostrophe read
        as "unterminated quoted name").
        """
        head = text.lstrip()
        if not (head.startswith("def ") or head.startswith("macro ")
                or head.startswith("#")):
            return False
        return _defs_only(text)

    def add_defs(self, text: str) -> str:
        """Add `def`/`macro` statements to the session's table.

        Validated against the whole standing table first, so a bad
        cell leaves the table untouched. The names defined here
        resolve in every later query, whichever document it runs
        against. Stored stripped of `#` comment lines: the table is
        prepended to query text, and the query lexer itself has no
        comment syntax.
        """
        stripped = "\n".join(
            "" if line.lstrip().startswith("#") else line
            for line in text.splitlines()
        )
        candidate = f"{self.defs_text}{stripped}\n"
        _parse_defs(candidate)  # raises ValueError with the position
        self.defs_text = candidate
        names = [
            tok.split("(")[0].split(":")[0].strip()
            for line in text.splitlines()
            for tok in [line.strip().removeprefix("def ").removeprefix("macro ")]
            if line.strip().startswith(("def ", "macro "))
        ]
        return "defined: " + ", ".join(n for n in names if n)

    # -- mounting ------------------------------------------------
    def mount(self, line: str) -> str:
        """Mount sources by their mount strings.

        ``mount shelf.json`` (the one source at the root, an apex
        mount), ``mount lib=shelf.json authors=authors.csv`` (named
        mounts), ``mount lib=?null=NA`` (a mounted source read again
        under options), as on a command line: quotes around an
        operand that holds a space. ``--graft`` and ``--no-graft``
        hold for the session from the line that gives one.
        """
        args = shlex.split(line)
        # --descend, the pre-0.24 spelling of --graft, is refused
        # with the pointer, as qua refuses it.
        if "--descend" in args:
            raise ValueError("--descend is retired: write --graft")
        graft = "--graft" in args
        no_graft = "--no-graft" in args
        flags = {"--graft", "--no-graft"}
        strings = [a for a in args if a not in flags]
        if graft and no_graft:
            raise ValueError("--graft and --no-graft conflict")
        if not strings:
            raise ValueError(
                "usage: mount MOUNT-STRING [MOUNT-STRING ...] [--graft | --no-graft]"
            )
        return self._mount_strings(
            strings, (graft, no_graft) if graft or no_graft else None
        )

    def _mount_strings(self, strings, flags=None) -> str:
        """Apply mount strings under the session's rules.

        The rules are the engine's, one writing for quai, the
        browser's session and this one. The document over the new
        sources is opened before anything is replaced, so a mount
        that is refused leaves the session as it was; it runs with
        the session's memory, so what the notebook pushed stays.
        Returns what the line says: where the sources stand, with
        those read again beside the line's own, and the warnings
        (the drop of an apex mount, a mount that took another's
        place).
        """
        sources, warnings, _brought, again = _session_mount(
            self.sources, strings, self.doc
        )
        graft, no_graft = flags if flags is not None else self.flags
        document = self._document(sources, (graft, no_graft))
        self.doc = self._adopt(document)
        self.sources = sources
        self.flags = (graft, no_graft)
        # the session's own sources answer the next query
        self.default = None
        # (a string that reads a source again under options says
        # where the sources stand as one that brings a source does:
        # every source is read again by it too, and it said nothing)
        said = [f"mounted: {self.mounted()}{self._read_again(again)}"]
        return "\n".join([*said, *warnings])

    def _document(self, sources, flags=None, cells=None) -> Document:
        """The session's one document over `sources`, under the
        declarations of its model cells (`cells`, where a cell being
        taken is among them). It is built before anything is
        replaced: sources that do not open, and sources the model
        does not hold against (a `ref` whose container went with a
        mount), are refused here and the session stands as it was.
        """
        graft, no_graft = flags if flags is not None else self.flags
        return _session_document(
            sources, graft, no_graft, self.doc,
            self.model_cells if cells is None else cells,
        )

    @staticmethod
    def _read_again(names) -> str:
        # What stood and stays was read again with the line (the
        # user's ruling of 2026-12-01): the session's tree is built
        # anew from all its sources at every change of them.
        if not names:
            return ""
        return " (read again: " + ", ".join(f"/{n}" for n in names) + ")"

    def mounted(self) -> str:
        """Where the session's sources stand, as a mount line says it."""
        if not self.sources:
            return "(nothing mounted)"
        if len(self.sources) == 1 and self.sources[0][0] is None:
            return "/ (an apex mount: the one source is the root)"
        return ", ".join(f"/{name}" for name, _ in self.sources)

    # -- the mount line ------------------------------------------
    def mount_line(self, text: str):
        """Apply a cell or a line that is mount statements alone.

        The mount statement is a line of every session:
        ``mount lib=shelf.json
        authors=authors.csv;``, ``mount lib=?null=NA`` to read a
        mounted source again under options (``mount ?null=NA`` for
        the one source), several statements, a closing ``;`` or
        none. Returns what the line says, the empty text where it
        says nothing, and ``None`` for any other text. The colon
        statement of 0.75 (``mount NAME: target``) is refused with
        the line that replaces it.
        """
        strings = _mount_statements(text)
        if strings is None:
            return None
        return self._mount_strings(strings)

    def remount_line(self, text: str):
        """``remount``, a line of its own: every source read again as
        it was mounted, target and options. The memory and the
        labelled cells stay. Returns what the line says; ``None``
        for any other text. It takes no operand.
        """
        words = text.strip().rstrip(";").split()
        if not words or words[0] != "remount":
            return None
        if len(words) > 1:
            # (the sentence of every session's host: quarb-session)
            raise ValueError(
                "'remount' reads every source again and takes no operand: "
                f"'{' '.join(words[1:])}' was given; to read one source under "
                "other options, 'mount NAME=?options'"
            )
        if not self.sources:
            raise ValueError("no source is mounted: nothing to read again")
        self.doc = self._adopt(self._document(self.sources))
        return f"remounted: {self.mounted()}"

    def unmount_line(self, text: str):
        """``unmount NAME …``, a line of its own: the named mounts
        leave the session. The
        memory and the labelled cells stay; with the last one gone
        the session has no source, as one started with none, and a
        source mounted with no name is an apex mount again. An apex
        mount has no name and is not unmounted: a mount over it takes
        its place. Returns what the line says; ``None`` for any other
        text.
        """
        words = text.strip().rstrip(";").split()
        if not words or words[0] != "unmount":
            return None
        gone = words[1:]
        sources, again = _session_unmount(self.sources, gone)
        # (with no source left the document is a bare root that keeps
        # the session's memory)
        self.doc = self._adopt(self._document(sources))
        self.sources = sources
        left = ", ".join(f"/{name}" for name in gone)
        stands = (
            f"mounted: {self.mounted()}{self._read_again(again)}"
            if sources
            else "nothing is mounted"
        )
        return f"unmounted: {left}; {stands}"

    def session_line(self, text: str):
        """Apply a line that is the session's own and no query: the
        mount statement, ``remount``, ``unmount``. Returns what the
        line says (the empty text where it says nothing), and
        ``None`` for any other text.
        """
        for read in (self.mount_line, self.remount_line, self.unmount_line):
            said = read(text)
            if said is not None:
                return said
        return None

    def model_cell(self, text: str):
        """Take a model cell: a cell whose first word is a statement
        of a model other than ``def`` and ``macro``, read whole by the
        model's parser, as ``quai --run`` reads a file's.

        Its mounts are applied together under the session's rules,
        its declarations (``unit``, ``ref``, ``node``, ``edge``, …)
        join those of the model cells before it and lie over the
        sources from here on, and its definitions go to the session's
        table. The cell is held against the sources where it is
        taken: one that is refused (a statement that does not read, a
        ``ref`` whose container is not there) leaves the session as
        it was, its mounts too. Returns what the cell says, where its
        sources stand if it mounted and the names it defined, and
        ``None`` for a text that is no model cell.
        """
        read = _model_cell(text)
        if read is None:
            return None
        strings, defs = read
        if strings:
            sources, warnings, _brought, again = _session_mount(
                self.sources, strings, self.doc
            )
        else:
            sources, warnings, again = list(self.sources), [], []
        if defs.strip():
            # read with the table before anything is replaced
            _parse_defs(f"{self.defs_text}{defs}\n")
        cells = [*self.model_cells, text]
        document = self._document(sources, cells=cells)
        self.doc = self._adopt(document)
        self.sources = sources
        self.model_cells = cells
        said = []
        if strings:
            # the session's own sources answer the next query
            self.default = None
            said.append(f"mounted: {self.mounted()}{self._read_again(again)}")
        if defs.strip():
            said.append(self.add_defs(defs))
        return "\n".join([*said, *warnings])

    def session_lines(self, lines):
        """A cell's leading lines that are the session's own, and a
        model cell. Returns what they said and the lines that remain:
        the cell's query, or its definitions.

        A mount statement stands on a line of its own, its ``;``
        written or not. The mount lines that stand together are one
        mount, applied at once, as a file's cell of them is (two
        lines, ``mount shelf.json`` and ``mount
        authors=authors.csv``, mount both: each applied by itself,
        the second dropped the first, an apex mount). ``remount`` and
        ``unmount`` are a line each. Where a statement of a model
        follows (``unit``, ``ref``, ``node``, …), the mount lines
        before it and everything after are a model cell
        (:meth:`model_cell`).
        """
        said = []
        lines = list(lines)
        while lines:
            run = 0
            while run < len(lines) and _mount_statements(lines[run]) is not None:
                run += 1
            mounts = [
                line if line.rstrip().endswith(";") else line.rstrip() + ";"
                for line in lines[:run]
            ]
            rest = lines[run:]
            if rest and _opens_model_cell(rest[0]):
                said.append(self.model_cell("\n".join([*mounts, *rest])))
                lines = []
                break
            if run:
                said.append(self.mount_line("\n".join(mounts)))
                lines = rest
                continue
            line = self.remount_line(lines[0])
            if line is None:
                line = self.unmount_line(lines[0])
            if line is None:
                break
            said.append(line)
            lines.pop(0)
        return [line for line in said if line], lines

    def connect(self, line: str) -> str:
        """Register a resident target set (served by qua --resident).

        The daemon is spawned or reused by the qua client itself on
        the first query; repeated queries hit the standing arbor.
        """
        args = shlex.split(line)
        if not args:
            raise ValueError("usage: connect NAME PATH [PATH ...] [FLAGS]")
        name, rest = args[0], args[1:]
        if not rest:
            raise ValueError("usage: connect NAME PATH [PATH ...] [FLAGS]")
        self.resident[name] = rest
        self.default = name
        return f"resident session {name!r}: {' '.join(rest)}"

    # -- running -------------------------------------------------
    def use(self, name: str) -> str:
        """Choose what answers a query with no name: a resident
        target set by its name, or, with none, the session's own
        sources."""
        if not name:
            self.default = None
            return "default: the session's sources"
        self._pick(name)  # validates
        self.default = name
        return f"default: {name}"

    def _pick(self, name: str | None) -> str | None:
        """The resident target set a query goes to, or None for the
        session's own sources."""
        if name:
            if name not in self.resident:
                have = ", ".join(sorted(self.resident)) or "none"
                raise KeyError(
                    f"no resident session {name!r} (have: {have}); the "
                    "notebook's own sources are one session, queried with no name"
                )
            return name
        if self.default:
            return self.default
        # (after the last mount was taken away the document is a
        # bare root: an expression answers there)
        if self.doc is not None:
            return None
        if len(self.resident) == 1:
            return next(iter(self.resident))
        raise RuntimeError(
            "no source is mounted: mount one, or connect a resident session"
        )

    def complete(self, text: str, cursor_pos: int):
        """Path completions from the live default document.

        Given the query text and cursor, complete the path segment
        under the cursor against the mounted arbor's real child
        names — ``/users/*/na`` offers ``name`` because the data
        has it. Returns ``(matches, start, end)`` (end == cursor).
        Resident sessions and non-navigable spots yield nothing.
        """
        try:
            name = self._pick(None)
        except Exception:
            return [], cursor_pos, cursor_pos
        if name is not None or self.doc is None:
            return [], cursor_pos, cursor_pos
        doc = self.doc
        # The segment under the cursor: back to the last '/', but a
        # path only navigates from a '/', not from inside a literal.
        left = text[:cursor_pos]
        slash = left.rfind("/")
        if slash < 0:
            return [], cursor_pos, cursor_pos
        seg = left[slash + 1 :]
        stops = set(" \t\"'()[]|")
        if any(c in stops for c in seg):
            return [], cursor_pos, cursor_pos
        parent = left[:slash]
        # Trim any pipe/paren-scoped fragment back to the path root.
        for i in range(len(parent) - 1, -1, -1):
            if parent[i] in " \t|(":
                parent = parent[i + 1 :]
                break
        # Inside an unclosed predicate `[ ... `, the path is relative
        # to the node the predicate hangs on: splice the enclosing
        # path onto the relative fragment.
        if parent.count("[") > parent.count("]"):
            base, _, rel = parent.rpartition("[")
            parent = base.rstrip("/") + rel
        parent = parent.rstrip("/")
        # `parent` is now a path like "/users/*" or "" (root).
        query = f"{parent}/*:name" if parent else "/*:name"
        try:
            names = [str(n) for n in doc.values(query)]
        except Exception:
            return [], cursor_pos, cursor_pos
        matches = sorted({n for n in names if n.startswith(seg) and n != ""})
        return matches, slash + 1, cursor_pos

    def run(self, query: str, name: str | None = None) -> QuarbResult:
        picked = self._pick(name)
        if self.defs_text or self.history_text:
            # Prepend the fragment table and the labelled cells; the
            # engine takes inline defs ahead of the query in one text.
            query = f"{self.defs_text}{self.history_text}{query}"
        if picked is not None:
            argv = [self.qua, "--resident", query, *self.resident[picked]]
            proc = subprocess.run(argv, capture_output=True, text=True)
            if proc.returncode != 0:
                raise RuntimeError(proc.stderr.strip() or "qua --resident failed")
            lines = proc.stdout.splitlines()
            result = _lines_result(lines)
            # The client prints the run's diagnostics on its stderr,
            # one per line; they belong to this result.
            result.diagnostics = _parse_diag_lines(proc.stderr)
            return result
        return _result(self.doc, query)
