"""The Quarb Jupyter kernel: every cell is a query.

Install the kernelspec once::

    python -m quarb.kernel install        # --user by default

then pick **Quarb** in the Jupyter launcher. A ``.quai`` notebook
(the file ``quai --run`` replays) becomes a notebook of this
kernel with::

    python -m quarb.kernel convert FILE.quai [OUT.ipynb]

its prose blocks markdown cells and each of its cells a code cell
(:func:`convert`). Cells are Quarb
queries against the session's mounts; a small directive family
(lines starting with ``%``) manages state:

- ``%python`` — the rest of the cell is Python (build a fixture,
  post-process, plot); the namespace persists, ``session`` is the
  live session, and ``_`` is the last query result.
- (``%mount`` is retired in 0.76: the mount statement is a cell's
  line, below.)
- ``%connect NAME PATH [PATH ...]`` — a resident target set
  served by ``qua --resident`` (for arbors too large to rebuild
  per notebook; needs the qua binary on PATH).
- ``%use NAME`` — send the cells to a resident target set; ``%use``
  alone, back to the session's own sources.
- ``%docs`` — list what's mounted; ``%docs NAME`` — a command's
  page from the inventory (``%docs @|`` one pipe's commands). A
  cell ``man NAME`` is the same page: ``man sort``, ``man <=>``,
  ``man syntax``.
- ``%translate LANG QUERY`` — show a jq / xpath / sql query as
  Quarb text.

The mount statement is a cell's line, as it is a line in quai:
``mount lib=shelf.json authors=authors.csv`` mounts sources
in-process (directories, SQLite, kaiv, ``git:PATH``, archives,
XLSX, source files, text formats). The notebook holds one session:
a source alone with no name is the root (an apex mount),
``NAME=TARGET`` a named mount; a mount over an apex mount drops it,
named mounts add up, a standing name is replaced.
``mount ledger=?delimiter=semicolon&decimal=comma`` reads a mounted
source again under options, the name left out where one source is
mounted (``mount ?null=NA``). ``remount`` reads every source
again; ``unmount NAME`` takes a named mount away. A cell's leading
lines that are such statements, one a line, are applied in order,
and what follows them is the cell's query.

A cell holding only ``def``/``macro`` statements (and ``#``
comments) extends the session's fragment table instead of
running: the names it defines resolve in every later cell, so an
early cell can build the notebook's small analysis library.

A result that closes in ``@| pretty`` renders as an HTML table,
a table value as its grid on its own, and a drawing (``@| tree``,
``@| histogram``) as its HTML; everything else prints as plain
lines, a record stream as its records. The wrapper delegates all
protocol plumbing to ipykernel (``pip install quarb[jupyter]``).
"""

from __future__ import annotations

import contextlib
import os
import sys
import tempfile
from pathlib import Path

from . import translate
from .session import Session

BANNER = "Quarb — one query language for every tree (quarb.org)"


def _make_kernel_class():
    from ipykernel.kernelbase import Kernel

    class QuarbKernel(Kernel):
        implementation = "quarb"
        implementation_version = "0.3"
        language = "quarb"
        language_version = "0.3"
        language_info = {
            "name": "quarb",
            # The MIME and codemirror_mode the quarb-lab JupyterLab
            # extension registers its highlighting under; without the
            # extension these degrade to plain text.
            "mimetype": "text/x-quarb",
            "codemirror_mode": "quarb",
            "file_extension": ".quarb",
        }
        banner = BANNER

        def __init__(self, **kwargs):
            super().__init__(**kwargs)
            self.qsession = Session()
            # A persistent namespace for %python escapes — build a
            # fixture, post-process a result, plot. The last query
            # result is bound to `_`.
            import types

            import quarb as _quarb

            # The namespace is a module's dictionary, so that the
            # session stands in it as the magics' session stands in
            # IPython's (the user's ruling of 2026-12-01, "A2. yes"):
            # a variable a %python cell set is `$,x` in a query
            # unless a pushed name shadows it, and a function one
            # defined is the command `| py:f`.
            self.pymodule = types.ModuleType("quarb_kernel_python")
            self.pyns = self.pymodule.__dict__
            self.pyns.update({"quarb": _quarb, "session": self.qsession, "_": None})
            self.qsession.stand_in(self.pymodule)

        # -- the running cell ------------------------------------
        def set_parent(self, ident, parent, channel="shell"):
            # The process's output streams are told which cell runs,
            # as IPython's shell tells them: what a function of a
            # %python cell writes on Python's standard error while a
            # query calls it belongs to that query's cell. Without
            # this such a line belonged to no cell.
            super().set_parent(ident, parent, channel)
            if channel == "shell":
                for stream in (sys.stdout, sys.stderr):
                    if hasattr(stream, "set_parent"):
                        stream.set_parent(parent)

        @contextlib.contextmanager
        def _engine_said(self, silent):
            # What the engine writes on the process's standard error
            # while a query runs, sent into the query's cell before
            # its answer. A failed call is null and says why there
            # ("standard error passes through", spec: Environment
            # Commands): the cell showed `None` and no reason. Taken
            # here, around the run, and not left to the kernel's own
            # watcher of the stream, whose line can arrive after the
            # cell is done.
            sys.stderr.flush()
            kept = os.dup(2)
            with tempfile.TemporaryFile() as taken:
                os.dup2(taken.fileno(), 2)
                try:
                    yield
                finally:
                    os.dup2(kept, 2)
                    os.close(kept)
                    taken.seek(0)
                    said = taken.read().decode("utf-8", "replace")
                    if said and not silent:
                        self.send_response(
                            self.iopub_socket, "stream", {"name": "stderr", "text": said}
                        )

        # -- helpers ---------------------------------------------
        def _send_text(self, text: str):
            self.send_response(
                self.iopub_socket, "stream", {"name": "stdout", "text": text}
            )

        def _send_result(self, result):
            data = {"text/plain": repr(result)}
            html = result._repr_html_()
            if html:
                data["text/html"] = html
            self.send_response(
                self.iopub_socket,
                "execute_result",
                {"execution_count": self.execution_count, "data": data,
                 "metadata": {}},
            )

        def _directive(self, line: str) -> str:
            word, _, rest = line[1:].partition(" ")
            rest = rest.strip()
            if word == "mount":
                # retired in 0.76 (the user's ruling of 2026-12-01:
                # "If the language has a mount statement, then what is
                # the point of :mount and %mount?"): the statement is
                # a cell's line
                raise ValueError(
                    "'%mount' is retired in 0.76: the mount statement is a "
                    f"cell's line, 'mount {rest or 'NAME=TARGET'}'"
                )
            if word == "connect":
                return self.qsession.connect(rest)
            if word == "use":
                return self.qsession.use(rest)
            if word == "docs":
                if rest:
                    # the command inventory, as `qua man` prints it
                    from . import man
                    return man(*rest.split())
                resident = sorted(self.qsession.resident)
                if not resident:
                    return self.qsession.mounted()
                return "; ".join([
                    self.qsession.mounted(),
                    "resident: " + ", ".join(resident),
                ])
            if word == "translate":
                # `%translate jq [--lenient] FILTER`: the flag as
                # the command line takes it
                lang, _, src = rest.partition(" ")
                src = src.strip()
                lenient = src == "--lenient" or src.startswith("--lenient ")
                if lenient:
                    src = src[len("--lenient"):].strip()
                return translate(src, lang, lenient=lenient)
            raise ValueError(
                f"unknown directive %{word} "
                "(python, connect, use, docs, translate)"
            )

        # -- protocol --------------------------------------------
        def do_execute(
            self, code, silent, store_history=True,
            user_expressions=None, allow_stdin=False, *, cell_meta=None,
            cell_id=None,
        ):
            try:
                stripped = code.strip()
                # A cell opening with %python is Python all the way
                # down — an escape hatch for fixtures, post-
                # processing, plotting; the namespace persists.
                if stripped.split("\n", 1)[0].strip() in ("%python", "%%python"):
                    body = stripped.split("\n", 1)[1] if "\n" in stripped else ""
                    import io
                    import contextlib

                    buf = io.StringIO()
                    with contextlib.redirect_stdout(buf):
                        exec(body, self.pyns)  # noqa: S102 — user's own cell
                    if not silent and buf.getvalue():
                        self._send_text(buf.getvalue())
                    return {
                        "status": "ok",
                        "execution_count": self.execution_count,
                        "payload": [], "user_expressions": {},
                    }
                # `man sort`, `man @|`, `man syntax`: the manual, the
                # line every session host takes (`%docs NAME` is the
                # same text)
                first = stripped.split(None, 1)[0] if stripped else ""
                if first == "man" and "\n" not in stripped:
                    from . import man

                    words = [w.strip("'\"") or w for w in stripped.split()[1:]]
                    if not silent:
                        self._send_text(man(*words) + "\n")
                    return {
                        "status": "ok",
                        "execution_count": self.execution_count,
                        "payload": [], "user_expressions": {},
                    }
                lines = [l for l in stripped.splitlines() if l.strip()]
                directives = [l for l in lines if l.lstrip().startswith("%")]
                query_lines = [l for l in lines if not l.lstrip().startswith("%")]
                for d in directives:
                    out = self._directive(d.strip())
                    if not silent and out:
                        self._send_text(out + "\n")
                # The cell's leading lines that are the session's
                # own (the mount statement, a line each and the ones
                # that stand together applied at once; `remount`,
                # `unmount`), and a model cell (the user's ruling of
                # 2026-12-02): they say where the sources stand and
                # what the rules tell of the mount, and answer
                # nothing. What follows them is the cell's query.
                said, query_lines = self.qsession.session_lines(query_lines)
                if not silent:
                    for line in said:
                        self._send_text(line + "\n")
                if query_lines:
                    text = "\n".join(query_lines)
                    # A defs-only cell extends the session's fragment
                    # table: its names resolve in every later cell.
                    if Session.is_defs(text):
                        out = self.qsession.add_defs(text)
                        if not silent and out:
                            self._send_text(out + "\n")
                    else:
                        # `&_` is the last query cell that ran, `&-N`
                        # the N-th back, `&7` the cell of `In [7]`
                        # (ruling 2026-11-11): resolved to the label
                        # before the engine reads the cell
                        text = self.qsession.resolve_previous(text)
                        with self._engine_said(silent):
                            result = self.qsession.run(text)
                        self.pyns["_"] = result
                        # the cell that ran is `&N` by its execution
                        # count; a failed cell never gets here and
                        # takes none
                        if store_history and not silent:
                            self.qsession.remember(self.execution_count, text)
                        if not silent:
                            self._send_result(result)
            except Exception as e:  # noqa: BLE001 — kernel must not die
                if not silent:
                    self.send_response(
                        self.iopub_socket,
                        "error",
                        {"ename": type(e).__name__, "evalue": str(e),
                         "traceback": [f"{type(e).__name__}: {e}"]},
                    )
                return {
                    "status": "error", "execution_count": self.execution_count,
                    "ename": type(e).__name__, "evalue": str(e),
                    "traceback": [],
                }
            return {
                "status": "ok", "execution_count": self.execution_count,
                "payload": [], "user_expressions": {},
            }

        def do_complete(self, code, cursor_pos):
            matches, start, end = self.qsession.complete(code, cursor_pos)
            return {
                "status": "ok", "matches": matches,
                "cursor_start": start, "cursor_end": end, "metadata": {},
            }

    return QuarbKernel


KERNEL_JSON = {
    "argv": [sys.executable, "-m", "quarb.kernel", "-f", "{connection_file}"],
    "display_name": "Quarb",
    "language": "quarb",
}


def install(user: bool = False, prefix: str | None = None):
    """Write the kernelspec so Quarb appears in the launcher.

    Defaults to the running environment's prefix (the venv or
    conda env), which is what you want inside one; pass user=True
    for ~/.local, or an explicit prefix.
    """
    import json
    import sys
    import tempfile
    from pathlib import Path

    from jupyter_client.kernelspec import KernelSpecManager

    if not user and prefix is None:
        prefix = sys.prefix
    with tempfile.TemporaryDirectory() as td:
        d = Path(td) / "quarb"
        d.mkdir()
        (d / "kernel.json").write_text(json.dumps(KERNEL_JSON, indent=2))
        path = KernelSpecManager().install_kernel_spec(
            str(d), "quarb", user=user, prefix=prefix
        )
    print(f"installed kernelspec: {path}")


def convert(source, dest=None) -> Path:
    """Write the ``.quai`` file ``source`` as a notebook of the Quarb
    kernel, ``dest`` or the file's own name with ``.ipynb``.

    The file is split by the engine's one splitter of the format:
    a prose block is a markdown cell, a cell a code cell, in the
    file's order, so a cell's ordinal in the file is its execution
    count in a notebook run from the top (a ``man`` cell aside: it
    takes no ordinal in the file and a count in a notebook). A
    model cell is written with its statements one a line: in a
    notebook's cell a mount statement stands on a line of its own.

    The kernel's session takes a model cell as ``quai --run`` takes
    a file's (the user's ruling of 2026-12-02): its mounts applied
    together, its declarations over the sources, its definitions in
    the table. So every file converts. Nothing is run and no output
    is written: the cells answer when the notebook is run.

    A target written relative to the file resolves against the
    notebook's directory when the kernel runs, so the notebook is
    written beside the file by default.
    """
    import hashlib
    import json

    from . import _model_cell_statements, _quai_blocks

    source = Path(source)
    dest = Path(dest) if dest is not None else source.with_suffix(".ipynb")
    text = source.read_text(encoding="utf-8")
    cells = []
    for at, (kind, body) in enumerate(_quai_blocks(text)):
        statements = None if kind == "prose" else _model_cell_statements(body)
        if statements is not None:
            # one statement a line: a mount statement stands on its
            # line in a notebook's cell (one written over several is
            # joined), and the other statements are as written
            body = "\n".join(
                " ".join(line.strip() for line in s.splitlines()) + ";"
                if s.split(None, 1)[0] == "mount"
                else s + ";"
                for s in statements
            )
        lines = body.split("\n")
        cell = {
            "cell_type": "markdown" if kind == "prose" else "code",
            # (a cell's id: the same file gives the same notebook)
            "id": hashlib.sha256(f"{at}\n{body}".encode()).hexdigest()[:8],
            "metadata": {},
            "source": [line + "\n" for line in lines[:-1]] + lines[-1:],
        }
        if kind != "prose":
            cell.update(execution_count=None, outputs=[])
        cells.append(cell)
    notebook = {
        "cells": cells,
        "metadata": {
            "kernelspec": {"display_name": "Quarb", "language": "quarb", "name": "quarb"},
            "language_info": {
                "file_extension": ".quarb", "mimetype": "text/plain", "name": "quarb",
            },
        },
        "nbformat": 4,
        "nbformat_minor": 5,
    }
    dest.write_text(
        json.dumps(notebook, indent=1, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    return dest


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "install":
        install(user="--user" in sys.argv)
        return
    if len(sys.argv) > 1 and sys.argv[1] == "convert":
        if len(sys.argv) not in (3, 4):
            sys.exit("usage: python -m quarb.kernel convert FILE.quai [OUT.ipynb]")
        try:
            dest = convert(*sys.argv[2:])
        except (OSError, ValueError) as e:
            sys.exit(f"convert: {e}")
        print(f"wrote {dest}")
        if dest.resolve().parent != Path(sys.argv[2]).resolve().parent:
            print(
                "note: a target written relative to the file resolves against the "
                "notebook's directory when its kernel runs"
            )
        return
    if len(sys.argv) > 1 and sys.argv[1] == "demo":
        import shutil
        from importlib.resources import files

        dest = Path(sys.argv[2] if len(sys.argv) > 2 else ".") / "quarb-demo.ipynb"
        src = files("quarb").joinpath("examples/quarb-demo.ipynb")
        shutil.copyfile(str(src), dest)
        print(f"wrote {dest}")
        return
    from ipykernel.kernelapp import IPKernelApp

    IPKernelApp.launch_instance(kernel_class=_make_kernel_class())


if __name__ == "__main__":
    main()
