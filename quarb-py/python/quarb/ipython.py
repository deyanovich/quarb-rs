"""Quarb in Jupyter: ``%load_ext quarb.ipython``.

Magics
------

``%quarb_mount PATH [PATH ...] [--graft | --no-graft]``
    Open documents in-process for the session (directories,
    SQLite, kaiv, ``git:PATH``, archives, XLSX, source files, and
    the text formats). One path becomes the default document;
    several are addressed by file stem.

``%quarb_connect NAME PATH [PATH ...]``
    Register a *resident* target set, served by a ``qua
    --resident`` daemon — for arbors too large to rebuild per
    notebook (a whole kernel tree, a huge monorepo). The daemon is
    spawned or reused by qua's own client on the first query;
    later queries answer from the standing arbor. Requires the
    ``qua`` binary on PATH (``cargo install qua``).

``%quarb QUERY`` / ``%%quarb [NAME]``
    The line of ``%quarb`` reaches the engine as written: IPython
    fills ``$name`` and ``{expr}`` into a line magic from Python,
    and a query's own ``$_``, ``$$0`` and ``{2}`` were lost to it
    (the topic became the text of the last output), so the magic
    opts out. A cell magic's body was always left as written.

    A query that ran is kept under the number of its cell, as on
    the Quarb kernel: ``&7`` is the query of ``In [7]``, ``&_`` the
    last query that ran, ``&-2`` the one before it. A cell that
    failed, a mount line and a cell of definitions take no number.

    Run a query against the default (or named) document or
    resident session. A result closing in ``@| pretty`` renders
    as an HTML table (a table value as its grid on its own, a
    record stream without it as its records, in text); every
    result iterates as typed values (in-process documents keep
    quantities as ``quarb.Quantity``) and converts via ``.df`` /
    ``.df_magnitudes()``.

Python in a query
-----------------

The notebook's variables and functions are in reach of a query, from
the load of the extension.

A variable is read as ``$,name`` wherever the session holds no value
pushed under that name (a pushed name wins): a number, a text, a
list, a ``dict`` as a record, a ``datetime`` as an instant, a
``timedelta`` as a duration, a ``DataFrame`` as a table. The answer
of an earlier ``%quarb`` cell is ``$,_5`` (IPython's name for
``Out[5]``; ``$,_`` is the last one): one value as itself, several
as their list. A function, a class and a module are no values and
are refused toward their command.

A function is a command under ``py:``: ``| py:shout`` calls
``shout`` once for every thread, the thread's value its first
parameter, operands the parameters after it, options the keywords;
``@| py:total`` calls it once over the whole stream. A function
defined again in a later cell is read again. Where the notebook has
no such name a Python builtin answers, as in a cell: ``| py:len``,
``@| py:sorted(--reverse=true)``.

A resident session is served by another process and sees neither.

A ``%%quarb`` cell holding only ``def``/``macro`` statements
(and ``#`` comments) extends the session's fragment table
instead of running — its names resolve in every later cell.

A ``%%quarb`` cell that opens with a statement of a model (``unit``,
``ref``, ``node``, ``edge``, …), after mount lines or with none, is
a model cell, as a ``.quai`` file's: the session takes its mounts,
its declarations and its definitions, and a cell that is refused
leaves the session as it was.

The in-process engine holds mounted documents for the notebook
session — the same economy ``qua --resident`` buys the CLI —
so re-querying costs no re-parse.
"""

from __future__ import annotations

import functools

from .session import QuarbResult, Session  # noqa: F401  (re-export)


def _plain(error):
    """``error`` as a notebook shows it in one line.

    What the engine refuses reaches Python as a ``ValueError`` whose
    text is the engine's own line. IPython prints an exception with
    the frames it passed through, and those are the magic's own and
    IPython's: some forty lines above the one that says what was
    refused. IPython asks an exception for its own rendering first
    (``_render_traceback_``), so the error is raised as its own class
    under the same name, which renders as its last line did. The cell
    still fails, a run of the notebook stops at it, and the error is
    still a ``ValueError`` to whatever catches one.
    """
    kind = type(error)
    shown = type(
        kind.__name__,
        (kind,),
        {"_render_traceback_": lambda self: [f"{kind.__name__}: {self}"]},
    )
    return shown(*error.args)


def _plainly(magic):
    """A magic whose refusals a notebook shows in one line."""

    @functools.wraps(magic)
    def told(self, *args, **kwargs):
        try:
            return magic(self, *args, **kwargs)
        except (ValueError, RuntimeError) as error:
            raise _plain(error) from error

    return told


def load_ipython_extension(ipython):
    from IPython.core.magic import Magics, line_magic, cell_magic, magics_class

    try:
        from IPython.core.magic import no_var_expand
    except ImportError:  # an IPython before 7.3 has no opt-out

        def no_var_expand(fn):
            return fn

    @magics_class
    class QuarbMagics(Magics):
        def __init__(self, shell):
            super().__init__(shell)
            self.session = Session()
            # The notebook's own namespace (the user's rulings of
            # 2026-12-01): a variable is `$,x` in a query unless a
            # pushed name shadows it, and a function a cell defined
            # is the command `| py:f`, from the load of the
            # extension.
            self.session.stand_in(shell.user_module)

        def _run(self, query, name=None):
            # `&_` is the last query that ran, `&-N` the N-th back,
            # `&7` the query of `In [7]` (the kernel's rule, ruling
            # 2026-11-11; in the magics by the user's word of
            # 2026-12-01): resolved to the label before the engine
            # reads the query, and the query kept under its cell's
            # number once it has run. A query that fails takes none.
            text = self.session.resolve_previous(query)
            result = self.session.run(text, name)
            self.session.remember(self._cell_number(), text, replace=True)
            return result

        def _cell_number(self):
            # The number the notebook shows for the running cell,
            # `In [N]` and `Out[N]`: the display hook's. (Read in
            # IPython 9.18: the shell's own counter is advanced
            # before the cell runs, so it stands one ahead of the
            # cell while a magic runs.)
            hook = getattr(self.shell, "displayhook", None)
            number = getattr(hook, "prompt_count", None)
            return self.shell.execution_count if number is None else number

        @line_magic
        @_plainly
        def quarb_mount(self, line):
            """%quarb_mount MOUNT-STRING [MOUNT-STRING ...] [--graft | --no-graft]

            The notebook holds one session (the user's ruling of
            2026-12-01): a source alone with no name is the root (an
            apex mount), ``NAME=TARGET`` a named mount; a mount over
            an apex mount drops it, named mounts add up, a standing
            name is replaced.

            IPython fills a Python variable into this line, as into
            any line magic's (``%quarb_mount lib={path}``; the user's
            ruling of 2026-12-01): it is how a path a cell computed
            reaches a mount. (``%quarb`` opts out, a query's ``$``
            and braces being its own.)
            """
            said = self.session.mount(line)
            if said:
                print(said)

        @line_magic
        @_plainly
        def quarb_connect(self, line):
            """%quarb_connect NAME PATH [PATH ...]"""
            print(self.session.connect(line))

        @no_var_expand
        @line_magic
        @_plainly
        def quarb(self, line):
            """%quarb QUERY — run against the default document.

            The line is the query as written (the user's ruling of
            2026-12-01: "with any $ or brace lost, quarb would be of
            very limited use"): IPython's ``$name`` and ``{expr}``
            are not filled in.

            A mount line (``%quarb mount lib=shelf.json``, ``%quarb
            mount NAME=?options``) mounts sources or reads a mounted
            one again under the options, as ``%quarb_mount`` does;
            ``%quarb remount`` reads every source again. A statement
            of a model is a model cell of one line (``%quarb unit U =
            1.75 in;``), as in a ``%%quarb`` cell.
            """
            # A line that is the session's own and no query (the
            # mount statement, `remount`, `unmount`, a model's
            # statement) prints what it says.
            said, rest = self.session.session_lines([line] if line.strip() else [])
            for told in said:
                print(told)
            if line.strip() and not rest:
                return None
            return self._run(line)

        @cell_magic("quarb")
        @_plainly
        def quarb_cell(self, line, cell):
            """%%quarb [NAME] — the cell body is the query.

            NAME is a resident session's (``%quarb_connect``); with
            none the query runs against the notebook's own sources.

            A body holding only ``def``/``macro`` statements extends
            the session's fragment table; the names resolve in every
            later ``%quarb`` / ``%%quarb`` cell.

            A body that opens with a statement of a model (``unit``,
            ``ref``, ``node``, ``edge``, …), after mount lines or
            with none, is a model cell (the user's ruling of
            2026-12-02): its mounts are applied together, its
            declarations lie over the session's sources from here
            on, its definitions go to the table.
            """
            # the cell's leading lines that are the session's own, a
            # mount statement a line, and a model cell; what follows
            # them is the query
            said, rest = self.session.session_lines(
                [l for l in cell.strip().splitlines() if l.strip()]
            )
            for told in said:
                print(told)
            if not rest:
                return None
            body = "\n".join(rest)
            if Session.is_defs(body):
                print(self.session.add_defs(body))
                return None
            return self._run(body, line.strip() or None)

    ipython.register_magics(QuarbMagics)
