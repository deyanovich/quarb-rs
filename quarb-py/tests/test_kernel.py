"""The Quarb kernel end-to-end (jupyter_client) and the resident path."""
import json
import queue
import sqlite3

import pytest

pytest.importorskip("ipykernel")
pytest.importorskip("jupyter_client")


def _live_kernel(tmp_path_factory):
    """A live Quarb kernel via a manually-written kernelspec."""
    from jupyter_client.manager import KernelManager

    d = tmp_path_factory.mktemp("spec") / "quarb"
    d.mkdir()
    import sys

    (d / "kernel.json").write_text(json.dumps({
        "argv": [sys.executable, "-m", "quarb.kernel", "-f",
                 "{connection_file}"],
        "display_name": "Quarb", "language": "quarb",
    }))
    km = KernelManager(kernel_name="quarb")
    km.kernel_spec_manager.kernel_dirs.insert(0, str(d.parent))
    km.start_kernel()
    kc = km.client()
    kc.start_channels()
    kc.wait_for_ready(timeout=30)
    yield kc
    kc.stop_channels()
    km.shutdown_kernel(now=True)


@pytest.fixture(scope="module")
def kernel(tmp_path_factory):
    """The kernel the module's tests share, each mounting into it."""
    yield from _live_kernel(tmp_path_factory)


@pytest.fixture
def fresh_kernel(tmp_path_factory):
    """A kernel of the test's own: nothing mounted, no cell run."""
    yield from _live_kernel(tmp_path_factory)


def run_cell(kc, code, timeout=30):
    msg_id = kc.execute(code)
    outputs = []
    status = None
    while True:
        try:
            msg = kc.get_iopub_msg(timeout=timeout)
        except queue.Empty:
            break
        if msg["parent_header"].get("msg_id") != msg_id:
            continue
        t = msg["msg_type"]
        if t in ("stream", "execute_result", "error"):
            outputs.append(msg)
        if t == "status" and msg["content"]["execution_state"] == "idle":
            break
    # the reply to THIS cell: a reply left over from an earlier
    # request (the client's own at start, on a loaded machine) is
    # passed over, where it was taken for this cell's and a refused
    # cell read "ok" (seen once under load, 2026-12-23)
    while True:
        reply = kc.get_shell_msg(timeout=timeout)
        if reply["parent_header"].get("msg_id") == msg_id:
            break
    status = reply["content"]["status"]
    return status, outputs


def test_kernel_mount_and_query(kernel, tmp_path_factory):
    tmp = tmp_path_factory.mktemp("kdata")
    db = tmp / "shop.db"
    con = sqlite3.connect(db)
    con.executescript(
        "CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT);"
        "INSERT INTO artists VALUES (1, 'Holst');"
    )
    con.commit(); con.close()
    status, out = run_cell(kernel, f"mount {db}\n/artists/1::name")
    assert status == "ok"
    result = [o for o in out if o["msg_type"] == "execute_result"]
    assert result and "Holst" in result[0]["content"]["data"]["text/plain"]


def test_kernel_directives_and_errors(kernel):
    status, out = run_cell(kernel, "%docs")
    assert status == "ok"
    status, out = run_cell(kernel, "%bogus")
    assert status == "error"
    # `%mount`, retired in 0.76: refused with the statement that does
    # its work
    status, out = run_cell(kernel, "%mount lib=shelf.json")
    assert status == "error"
    errors = [o["content"]["evalue"] for o in out if o["msg_type"] == "error"]
    assert errors == [
        "'%mount' is retired in 0.76: the mount statement is a cell's line, "
        "'mount lib=shelf.json'"
    ]
    # The kernel survives errors: query again.
    status, _ = run_cell(kernel, "%docs")
    assert status == "ok"


def test_kernel_man_is_a_cell(kernel):
    # `man sort` as a cell: the manual, as `%docs sort` is; a glyph
    # and the list of glyphs the same
    status, out = run_cell(kernel, "man upper")
    assert status == "ok"
    text = "".join(o["content"]["text"] for o in out if o["msg_type"] == "stream")
    assert text.startswith("upper — the text in upper case")
    status, out = run_cell(kernel, "man <=>")
    assert status == "ok"
    text = "".join(o["content"]["text"] for o in out if o["msg_type"] == "stream")
    assert text.startswith("<=> — correlation")
    status, out = run_cell(kernel, "%docs upper")
    assert status == "ok"
    # a word the manual lacks is the cell's error
    status, _ = run_cell(kernel, "man qqqq")
    assert status == "error"


def test_kernel_cross_cell_defs(kernel, tmp_path_factory):
    tmp = tmp_path_factory.mktemp("kdefs")
    (tmp / "crew.json").write_text(
        '{"crew": [{"name": "Ada", "born": "1881-12-25"}]}'
    )
    run_cell(kernel, f"mount {tmp / 'crew.json'}")
    # A defs-only cell extends the fragment table, with comments.
    status, out = run_cell(
        kernel,
        "# Julian to Gregorian, 1900-1917\n"
        "def &gregorian: | tp('%Y-%m-%d') | $_ + '12d';",
    )
    assert status == "ok"
    streams = [o for o in out if o["msg_type"] == "stream"]
    assert streams and "&gregorian" in streams[0]["content"]["text"]
    # A later cell resolves the name.
    convert = '/crew/* | %(name = ::name; g = (::born | &gregorian))'
    status, out = run_cell(kernel, convert)
    assert status == "ok"
    result = [o for o in out if o["msg_type"] == "execute_result"]
    # The fragment's tp() yields a typed instant: a datetime repr.
    assert result and "1882, 1, 6" in result[0]["content"]["data"]["text/plain"]
    # A malformed defs cell leaves the table untouched.
    status, _ = run_cell(kernel, "def &broken: ;")
    assert status == "error"
    status, out = run_cell(kernel, convert)
    assert status == "ok"


def test_kernel_previous_line(kernel, tmp_path_factory):
    """`&_` is the last query cell that ran, `&-N` the N-th back,
    `&N` the cell of `In [N]` (ruling 2026-11-11): a cell that ran
    takes its execution count as its label."""
    tmp = tmp_path_factory.mktemp("kprev")
    (tmp / "books.json").write_text(
        '{"books": [{"title": "Anna Karenina"}, {"title": "Iliad"}]}'
    )
    run_cell(kernel, f"mount {tmp / 'books.json'}")

    def plain(code):
        status, out = run_cell(kernel, code)
        result = [o for o in out if o["msg_type"] == "execute_result"]
        text = result[0]["content"]["data"]["text/plain"] if result else ""
        count = result[0]["content"]["execution_count"] if result else None
        errors = [o["content"]["evalue"] for o in out if o["msg_type"] == "error"]
        return status, text, count, errors

    status, text, titles_at, _ = plain("/books/*::title")
    assert status == "ok" and "Anna Karenina" in text and "Iliad" in text
    # the line before this one, with a tail
    status, text, _, _ = plain("&_ @| count")
    assert status == "ok" and text.strip() == "2", text
    # a cell that fails takes no label: `&_` is still the count
    status, _, _, _ = plain("/books/*::titel |")
    assert status == "error"
    status, text, _, _ = plain("&_")
    assert status == "ok" and text.strip() == "2", text
    # three labelled cells back: the titles; and by its number
    status, text, _, _ = plain("&-3 | upper")
    assert status == "ok" and "ANNA KARENINA" in text, text
    status, text, _, _ = plain(f"&{titles_at} | upper")
    assert status == "ok" and "ILIAD" in text, text
    # the rounded twin
    status, text, _, _ = plain("(=_) @| count")
    assert status == "ok" and text.strip() == "2", text
    # past the first labelled cell
    status, _, _, errors = plain("&-99")
    assert status == "error"
    assert errors and "'&-99': no line 99 back" in errors[0], errors


def test_session_labels_and_previous():
    """The session's own: labels oldest first, a query that cannot
    be a fragment's body takes none."""
    from quarb.session import Session

    s = Session()
    with pytest.raises(ValueError, match="no line before this one"):
        s.resolve_previous("&_ | count")
    assert s.remember(3, "/books/*::title")
    assert s.remember(7, "&3 @| count")
    assert not s.remember(7, "/again"), "a label is past the last one"
    assert not s.remember(9, "def &x: /a ; /b"), "inline definitions"
    assert s.labels == [3, 7]
    assert s.resolve_previous("&_ | upper") == "&7 | upper"
    assert s.resolve_previous("&-2") == "&3"
    assert s.resolve_previous("(=_)") == "(=7)"
    assert s.resolve_previous('= "&_"') == '= "&_"'
    assert "def &3: /books/*::title ;" in s.history_text


def test_kernel_completion(kernel, tmp_path_factory):
    import json as _json
    tmp = tmp_path_factory.mktemp("kc")
    (tmp / "d.json").write_text('{"servers":[{"host":"a"}],"config":{}}')
    run_cell(kernel, f"mount {tmp / 'd.json'}")
    reply = kernel.complete("/serv", 5)
    msg = kernel.get_shell_msg(timeout=15)
    assert msg["content"]["matches"] == ["servers"]


def _texts(result):
    """A result's values as their texts, a null as None."""
    return [None if v is None else str(v) for v in result.values]


def test_session_mount_line(tmp_path):
    """The mount statement is the session's line (as it is in quai):
    it reads a mounted source again under options, and a refused
    line leaves the session as it was."""
    from quarb import _mount_statements as stmts
    from quarb.session import Session

    # what is one, and what is not: the statement's mount strings
    assert stmts("mount ledger=?delimiter=semicolon") == ["ledger=?delimiter=semicolon"]
    assert stmts("mount ?null=NA;") == ["?null=NA"]
    assert stmts("mount a=?x=1;\nmount b=?") == ["a=?x=1", "b=?"]
    assert stmts("mount lib=shelf.json authors=authors.csv;") == [
        "lib=shelf.json",
        "authors=authors.csv",
    ]
    assert stmts("/row | ::tons") is None
    assert stmts("mountain: ?x") is None
    assert stmts("") is None
    # the colon statement of 0.75, refused with the line that replaces it
    with pytest.raises(ValueError, match="write 'mount ledger=ledger.csv;'"):
        stmts("mount ledger: ledger.csv")

    ledger = tmp_path / "ledger.csv"
    ledger.write_text('port,tons\nPiraeus,"1,5"\nKoper,NA\n')
    s = Session()
    assert s.mount(str(ledger)) == "mounted: / (an apex mount: the one source is the root)"
    assert [str(v) for v in s.run("/row | ::tons").values] == ["1,5", "NA"]
    # by name: the one source answers to its file's; nothing is said
    # (a line that reads a source again under options says where the
    # sources stand, as every mount line does: it said nothing)
    assert (
        s.mount_line("mount ledger=?decimal=comma&null=NA")
        == "mounted: / (an apex mount: the one source is the root)"
    )
    assert _texts(s.run("/row | ::tons")) == ["1.5", None]
    # the options stand in place of the earlier ones
    s.mount_line("mount ledger=?null=NA")
    assert [str(v) for v in s.run("/row[1] | ::tons").values] == ["1,5"]
    assert s.run("/row[2] | ::tons").values == [None]
    # the name left out where one source is mounted; no options at
    # all is the bare target again
    s.mount_line("mount ?")
    assert [str(v) for v in s.run("/row | ::tons").values] == ["1,5", "NA"]
    # refused: the session stays as it was
    with pytest.raises(ValueError):
        s.mount_line("mount ledger=?delimiter=nonsense")
    assert [str(v) for v in s.run("/row | ::tons").values] == ["1,5", "NA"]
    with pytest.raises(ValueError, match="no source is mounted as 'nope'; the sources: ledger"):
        s.mount_line("mount nope=?null=NA")
    # no query is one
    assert s.mount_line("/row | ::tons") is None

    # two sources at once are named mounts: each by its own name, and
    # a line with no name is asked for one
    other = tmp_path / "ports.csv"
    other.write_text("port,sea\nPiraeus,Aegean\n")
    said = s.mount(f"{ledger} {other}").splitlines()
    assert said[0] == "mounted: /ledger, /ports"
    # the source that stood at the root is under its name now, and
    # the session is told
    assert said[1].startswith("warning APEX_DROPPED (")
    assert "it is mounted as /ledger now" in said[1]
    with pytest.raises(ValueError, match="name the source to re-read"):
        s.mount_line("mount ?null=NA")
    s.mount_line("mount ledger=?decimal=comma&null=NA")
    assert _texts(s.run("/ledger/row | ::tons")) == ["1.5", None]
    assert [str(v) for v in s.run("/ports/row | ::sea").values] == ["Aegean"]


def test_a_notebook_holds_one_session(tmp_path):
    """One set of sources and one memory (the user's ruling of
    2026-12-01): a mount over an apex mount drops it and says how to
    have both, named mounts add up, a standing name is replaced,
    `remount` reads every source again; what the session pushed
    stays through all of it. (Each mount line opened a document of
    its own.)"""
    from quarb.session import Session

    a = tmp_path / "a.json"
    b = tmp_path / "b.json"
    a.write_text('{"x": 1}')
    b.write_text('{"x": 2}')
    s = Session()
    assert s.mount(str(a)) == "mounted: / (an apex mount: the one source is the root)"
    s.run("= 5 | ,k")
    said = s.mount(str(b)).splitlines()
    assert said[0] == "mounted: / (an apex mount: the one source is the root)"
    assert said[1].startswith(f"warning APEX_DROPPED ({b}): '{a}' stood at the root")
    assert f"to have both, 'mount a={a} b={b}'" in said[1]
    assert said[1].endswith("Mount both under names: man APEX_DROPPED")
    assert s.run("/x::").values == [2]
    assert s.run("= $,k").values == [5]
    # named mounts add up
    assert s.mount(f"a={a}") .splitlines()[0] == "mounted: /a"
    # (what stood and stays is read again with the line, and the
    # session's own line says so)
    assert s.mount(str(b)) == "mounted: /a, /b (read again: /a)"
    assert (s.run("/a/x::").values, s.run("/b/x::").values) == ([1], [2])
    # a mount under a name that stands takes its place, and says so
    said = s.mount(f"a={b}").splitlines()
    assert said[0] == "mounted: /a, /b (read again: /b)"
    assert len(said) == 2, "the info that /b was read again is not shown at this level"
    assert said[1].startswith(f"warning MOUNT_REPLACED (a={b}): /a was '{a}' and is '{b}' now")
    assert s.run("/a/x::").values == [2]
    # the statement is the same act
    assert s.mount_line(f"mount c={a};") == "mounted: /a, /b, /c (read again: /a, /b)"
    # `remount`: the files are read again; the memory stays
    b.write_text('{"x": 3}')
    assert s.run("/b/x::").values == [2]
    assert s.remount_line("remount") == "remounted: /a, /b, /c"
    assert s.run("/b/x::").values == [3]
    assert s.run("= $,k").values == [5]
    with pytest.raises(ValueError, match="takes no operand: 'b' was given"):
        s.remount_line("remount b")
    assert s.remount_line("/x::") is None
    # a refused mount leaves the session as it was
    with pytest.raises(ValueError):
        s.mount(f"d={tmp_path / 'nosuch.json'}")
    assert s.mounted() == "/a, /b, /c"
    # a node reference belongs to the reading it was taken from: after
    # a mount or a remount its read is refused by name
    s.run("/a/x | .t | $.t | ,node")
    assert s.run("= $,node | ::").values == [3]
    s.remount_line("remount")
    with pytest.raises(ValueError, match="',node' holds a reference to a node"):
        s.run("= $,node | ::")
    s.run("/a/x | .t | $.t | ,node")
    s.mount(f"e={a}")
    with pytest.raises(ValueError, match="push it again"):
        s.run("= $,node")
    assert s.run("= $,k").values == [5]
    # a query's name is a resident session's alone
    with pytest.raises(KeyError, match="no resident session 'a'"):
        s.run("/x::", "a")
    # `unmount NAME …`: the named mounts leave; a name that mounts
    # nothing refuses the line and nothing leaves
    with pytest.raises(ValueError, match="no source is mounted as 'zz'; the sources: a, b, c, e"):
        s.unmount_line("unmount a zz")
    assert (
        s.unmount_line("unmount a b;")
        == "unmounted: /a, /b; mounted: /c, /e (read again: /c, /e)"
    )
    assert s.run("/c/x::").values == [1]
    # the last one away: no source, the memory still there, and a
    # source with no name is an apex mount again
    assert s.unmount_line("unmount c e") == "unmounted: /c, /e; nothing is mounted"
    assert s.run("= $,k + 1").values == [6]
    assert s.mount(str(a)) == "mounted: / (an apex mount: the one source is the root)"
    assert s.run("/x::").values == [1]
    with pytest.raises(ValueError, match="an apex mount and has no name"):
        s.unmount_line("unmount a")
    assert s.unmount_line("/x::") is None


def test_kernel_a_cell_mounts_and_then_asks(fresh_kernel, tmp_path_factory):
    """A cell's leading lines that are the session's own (the mount
    statement, `remount`, `unmount`), one statement a line, are
    applied in order, and what follows them is the cell's query: what
    `%mount FILE` over a query was. The mount lines that stand
    together are one mount, applied at once, as a file's cell of them
    is. A cell of such lines alone says where the sources stand."""
    kernel = fresh_kernel
    tmp = tmp_path_factory.mktemp("kcell")
    (tmp / "a.json").write_text('{"x": 1}')
    (tmp / "b.json").write_text('{"x": 2}')

    def said(out):
        return "".join(o["content"]["text"] for o in out if o["msg_type"] == "stream")

    def answers(out):
        return [o["content"]["data"]["text/plain"] for o in out
                if o["msg_type"] == "execute_result"]

    status, out = run_cell(kernel, f"mount a={tmp / 'a.json'}\nmount b={tmp / 'b.json'};\n/b/x::")
    assert status == "ok", out
    assert said(out) == "mounted: /a, /b\n"
    assert answers(out) == ["2"]
    status, out = run_cell(kernel, "unmount a\nremount\n/* | :name")
    assert status == "ok", out
    assert said(out) == "unmounted: /a; mounted: /b (read again: /b)\nremounted: /b\n"
    assert answers(out) == ["b"]
    # a cell of the session's lines alone answers nothing
    status, out = run_cell(kernel, "unmount b")
    assert status == "ok" and said(out) == "unmounted: /b; nothing is mounted\n"
    assert answers(out) == []


def test_kernel_mount_line(kernel, tmp_path_factory):
    """The mount line as a cell: it went to the engine as a query."""
    tmp = tmp_path_factory.mktemp("kmount")
    ledger = tmp / "grain.csv"
    ledger.write_text('port,tons\nPiraeus,"1,5"\nKoper,NA\n')
    status, out = run_cell(kernel, f"mount {ledger}\n/row | ::tons")
    assert status == "ok"
    result = [o for o in out if o["msg_type"] == "execute_result"]
    assert result and "1,5" in result[0]["content"]["data"]["text/plain"]
    # the line answers nothing
    status, out = run_cell(kernel, "mount grain=?decimal=comma&null=NA")
    assert status == "ok"
    assert not [o for o in out if o["msg_type"] in ("execute_result", "error")]
    status, out = run_cell(kernel, "/row[1] | ::tons")
    result = [o for o in out if o["msg_type"] == "execute_result"]
    assert status == "ok" and result
    assert "1.5" in result[0]["content"]["data"]["text/plain"]
    # a source that is not mounted is said so, the sources named
    status, out = run_cell(kernel, "mount nope=?null=NA")
    assert status == "error"
    errors = [o for o in out if o["msg_type"] == "error"]
    assert errors and "no source is mounted as 'nope'" in errors[0]["content"]["evalue"]


def test_kernel_python_in_a_query(kernel, tmp_path_factory):
    """What a %python cell defined is in reach of a query.

    The user's rulings of 2026-12-01 ("A2. yes"): a variable is
    `$,x` unless a pushed name shadows it, a function the command
    `| py:f`, and `$,_` the last query's answer.
    """
    tmp = tmp_path_factory.mktemp("kpy")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Argo", "oars": 50}, {"name": "Paralos", "oars": 170}]}'
    )

    def answer(code):
        status, out = run_cell(kernel, code)
        assert status == "ok", out
        return [o["content"]["data"]["text/plain"] for o in out
                if o["msg_type"] == "execute_result"]

    status, _ = run_cell(
        kernel,
        "%python\nleast = 100\ndef shout(s, mark='!'):\n    return s.upper() + mark\n",
    )
    assert status == "ok"
    assert answer(f"mount {tmp / 'fleet.json'}\n/ships/*[::oars > $,least]::name | py:shout") == [
        "PARALOS!"
    ]
    # the variable as it stands when the query reads it
    run_cell(kernel, "%python\nleast = 10")
    assert answer("/ships/*[::oars > $,least]::name | py:shout(--mark='?')") == ["ARGO?\nPARALOS?"]
    # the last query's answer, one value as itself
    assert answer("/ships/* @| count") == ["2"]
    assert answer("= $,_ + 1") == ["3"]
    # a function is no value: refused toward its command
    status, out = run_cell(kernel, "= $,shout")
    assert status == "error"
    why = [o for o in out if o["msg_type"] == "error"][0]["content"]["evalue"]
    assert "'| py:shout'" in why, why


def test_kernel_a_failed_call_says_why_in_its_cell(kernel, tmp_path_factory):
    """A failed call is null and its reason is in the cell.

    Spec, Environment Commands: "A failed call, a nonzero exit or a
    raised exception, yields null after the plain pipe … standard
    error passes through." The engine writes the reason on the
    process's standard error; the kernel showed `None` and nothing
    else, the line belonging to no cell.
    """
    tmp = tmp_path_factory.mktemp("kfail")
    (tmp / "fleet.json").write_text('{"ships": [{"name": "Argo"}]}')
    status, _ = run_cell(
        kernel,
        "%python\ndef boom(s):\n    raise ValueError('no berth for ' + s)\n",
    )
    assert status == "ok"
    status, out = run_cell(kernel, f"mount {tmp / 'fleet.json'}\n/ships/* | ::name | py:boom")
    assert status == "ok", out
    answers = [o["content"]["data"]["text/plain"] for o in out
               if o["msg_type"] == "execute_result"]
    assert answers == ["None"]
    said = "".join(o["content"]["text"] for o in out
                   if o["msg_type"] == "stream" and o["content"]["name"] == "stderr")
    assert "py:boom: no berth for Argo" in said, out


def test_the_demo_notebook_runs(fresh_kernel):
    """`python -m quarb.kernel demo` hands out a notebook that runs.

    Every code cell of the packaged notebook ends ok on the kernel,
    every query cell answers something, and each answer is the one
    stored in the file. (0.75.0 shipped it with four cells refused
    for retired spellings, `~>`, `rec(…)` and `$*1`; and its stored
    outputs were empty before that, the album cells running against
    the last source mounted, where the table has another path.)
    On a kernel of its own, as a reader's is: the first cell prints
    what the session has mounted.
    """
    from importlib.resources import files

    kernel = fresh_kernel

    nb = json.loads(files("quarb").joinpath("examples/quarb-demo.ipynb").read_text())
    code_cells = [(i, c) for i, c in enumerate(nb["cells"]) if c["cell_type"] == "code"]
    assert len(code_cells) == 8
    answers = 0
    for i, cell in code_cells:
        code = "".join(cell["source"])
        first = code.strip().splitlines()[0]
        status, out = run_cell(kernel, code)
        errors = [o["content"]["evalue"] for o in out if o["msg_type"] == "error"]
        assert status == "ok" and not errors, f"cell {i} ({first!r}): {errors}"
        got = [o["content"]["data"]["text/plain"] for o in out
               if o["msg_type"] == "execute_result"]
        stored = ["".join(o["data"]["text/plain"]) for o in cell["outputs"]
                  if o["output_type"] == "execute_result"]
        assert got == stored, f"cell {i} ({first!r})"
        for text in got:
            assert text.strip(), f"cell {i} ({first!r}) answers nothing"
            answers += 1
        streams = "".join(o["content"]["text"] for o in out if o["msg_type"] == "stream")
        stored_streams = "".join("".join(o["text"]) for o in cell["outputs"]
                                 if o["output_type"] == "stream")
        assert streams == stored_streams, f"cell {i} ({first!r})"
    # the five query cells: the keys followed, the two grids of
    # records, the criterion with a unit, the join across sources
    assert answers == 5


QUAI = """# The shelf

A note, with
    an indented line inside.

    mount lib=shelf.json
          authors=authors.csv;
    def &old: /lib/books/*[::year < 1700];

    &old::title

More prose.

    /lib/books/*
    | %(t = ::title;
        y = ::year)
"""


def _shelf(tmp):
    (tmp / "shelf.json").write_text(json.dumps({"books": [
        {"title": "La divina commedia", "year": 1320},
        {"title": "Don Quixote", "year": 1605},
        {"title": "Faust", "year": 1808},
    ]}))
    (tmp / "authors.csv").write_text("name,born\nDante,1265\n")
    quai = tmp / "shelf.quai"
    quai.write_text(QUAI, encoding="utf-8")
    return quai


def test_a_quai_file_becomes_a_notebook(tmp_path):
    """`python -m quarb.kernel convert FILE.quai` (the user's ruling of
    2026-12-01): a prose block a markdown cell, a cell a code cell, a
    model cell's statements one a line, in the file's order."""
    from quarb.kernel import convert

    quai = _shelf(tmp_path)
    dest = convert(quai)
    assert dest == tmp_path / "shelf.ipynb"
    nb = json.loads(dest.read_text(encoding="utf-8"))
    assert nb["nbformat"] == 4 and nb["nbformat_minor"] == 5
    assert nb["metadata"]["kernelspec"] == {
        "display_name": "Quarb", "language": "quarb", "name": "quarb",
    }
    cells = [(c["cell_type"], "".join(c["source"])) for c in nb["cells"]]
    assert cells == [
        ("markdown", "# The shelf"),
        ("markdown", "A note, with\n    an indented line inside."),
        ("code", "mount lib=shelf.json authors=authors.csv;\n"
                 "def &old: /lib/books/*[::year < 1700];"),
        ("code", "&old::title"),
        ("markdown", "More prose."),
        ("code", "/lib/books/*\n| %(t = ::title;\n    y = ::year)"),
    ]
    code = [c for c in nb["cells"] if c["cell_type"] == "code"]
    assert all(c["outputs"] == [] and c["execution_count"] is None for c in code)
    assert "outputs" not in nb["cells"][0]
    # every cell has an id of its own, and the same file gives the
    # same notebook
    ids = [c["id"] for c in nb["cells"]]
    assert len(set(ids)) == len(ids)
    again = convert(quai, tmp_path / "again.ipynb")
    assert again.read_text(encoding="utf-8") == dest.read_text(encoding="utf-8")


def test_a_converted_notebook_runs_in_the_kernel(fresh_kernel, tmp_path, monkeypatch):
    """The notebook's cells answer in the kernel what the file's cells
    answer in `quai --run`: the mount statement is the cell's line,
    the definition after it joins the session's table."""
    import os

    from quarb.kernel import convert

    nb = json.loads(convert(_shelf(tmp_path)).read_text(encoding="utf-8"))
    code = ["".join(c["source"]) for c in nb["cells"] if c["cell_type"] == "code"]
    # (the kernel resolves a relative target against its directory)
    status, _ = run_cell(fresh_kernel, f"%python\nimport os\nos.chdir({str(tmp_path)!r})")
    assert status == "ok"
    said = []
    for cell in code:
        status, out = run_cell(fresh_kernel, cell)
        assert status == "ok", (cell, out)
        said.append("".join(
            o["content"].get("text", "") or o["content"].get("data", {}).get("text/plain", "")
            for o in out
        ))
    assert "mounted: /lib, /authors" in said[0]
    assert said[1].split() == ["La", "divina", "commedia", "Don", "Quixote"]
    assert "Faust" in said[2] and "1808" in said[2]


def test_the_converter_converts_a_model_cell(tmp_path):
    """Every file converts (the user's ruling of 2026-12-02: the
    notebook's session takes a model cell): a model cell that declares
    is written as a cell, its mount statement on a line of its own. A
    cell that does not read is refused in the parser's words; the
    command says so in a line."""
    import subprocess
    import sys

    from quarb.kernel import convert

    model = tmp_path / "model.quai"
    model.write_text(
        "    mount lib=shelf.json\n"
        "          authors=authors.csv;\n"
        "    node /years/year: /lib/books/*::year @| unique;\n"
        "    ref /lib/books/*::year --> /years/year;\n\n"
        "    /years/*\n", encoding="utf-8")
    nb = json.loads(convert(model).read_text(encoding="utf-8"))
    assert ["".join(c["source"]) for c in nb["cells"]] == [
        "mount lib=shelf.json authors=authors.csv;\n"
        "node /years/year: /lib/books/*::year @| unique;\n"
        "ref /lib/books/*::year --> /years/year;",
        "/years/*",
    ]
    colon = tmp_path / "colon.quai"
    colon.write_text("    mount lib: shelf.json;\n", encoding="utf-8")
    with pytest.raises(ValueError) as e:
        convert(colon)
    assert "mount lib=shelf.json" in str(e.value)
    done = subprocess.run(
        [sys.executable, "-m", "quarb.kernel", "convert", str(colon)],
        capture_output=True, text=True,
    )
    assert done.returncode != 0
    assert done.stderr.startswith("convert: ") and "mount lib=shelf.json" in done.stderr
    done = subprocess.run(
        [sys.executable, "-m", "quarb.kernel", "convert", str(model)],
        capture_output=True, text=True,
    )
    assert done.returncode == 0 and done.stdout.startswith("wrote ")


MODEL_CELL = """mount lib=shelf.json authors=authors.csv;
unit U = 1.75 in;
node /years/year: /lib/books/*::year @| unique;
ref /lib/books/*::year --> /years/year;
def &old: /lib/books/*[::year < 1700];"""


def test_the_session_takes_a_model_cell(tmp_path, monkeypatch):
    """A notebook's session takes a model cell (the user's ruling of
    2026-12-02, "AS8: (b)"), as `quai --run` takes a file's: its
    mounts applied together under the session's rules, its
    declarations over the sources from there on, its definitions in
    the table. A cell that is refused leaves the session as it was,
    its mounts too. (The session took a cell's mounts and definitions
    and no other statement, and the converter refused a file that
    declared.)"""
    from quarb.session import Session

    _shelf(tmp_path)
    monkeypatch.chdir(tmp_path)
    s = Session()
    said, rest = s.session_lines(MODEL_CELL.splitlines())
    assert rest == []
    assert said == ["mounted: /lib, /authors\ndefined: &old"]
    # the container the cell declared, the definition, the unit
    assert _texts(s.run("/* | :name")) == ["lib", "authors", "years"]
    assert _texts(s.run("/years/* | ::")) == ["1320", "1605", "1808"]
    assert _texts(s.run("&old::title")) == ["La divina commedia", "Don Quixote"]
    assert _texts(s.run('= 2U | convert("in")')) == ["3.5 in"]
    assert _texts(s.run("/lib/books/*[3]::year-->:name")) == ["year"]
    # a later model cell joins the cells before it
    said, rest = s.session_lines(["unit shelf = 6 U;"])
    assert (said, rest) == ([], [])
    assert _texts(s.run('= 1shelf | convert("in")')) == ["10.5 in"]
    assert _texts(s.run("/years/* @| count")) == ["3"]
    # mount lines, each on its own line with its `;` or without, and
    # then a model's statement: one model cell
    said, rest = s.session_lines(
        ["mount more=shelf.json", "node /titles/title: /more/books/*::title;"]
    )
    assert said == ["mounted: /lib, /authors, /more (read again: /lib, /authors)"]
    assert _texts(s.run("/titles/* @| count")) == ["3"]
    # a model cell and no query: what follows a statement is the
    # model's, so a cell that goes on to a query is refused in the
    # parser's words and nothing of it is taken
    stood = (s.mounted(), list(s.model_cells))
    with pytest.raises(ValueError, match="model cell: unknown model statement '/again/books/\\*'"):
        s.session_lines(["mount again=shelf.json;", "unit V = 2 U;", "/again/books/*"])
    assert (s.mounted(), s.model_cells) == stood
    # a declaration the sources refuse: the cell's mount is not taken
    with pytest.raises(
        ValueError, match="reading the model: ref target 'nowhere' names nothing"
    ):
        s.session_lines(
            ["mount other=shelf.json;", "ref /other/books/*::year --> /nowhere/x;"]
        )
    assert (s.mounted(), s.model_cells) == stood
    # nor a declaration the model has already
    with pytest.raises(ValueError, match="reading the model: unit U: declared already"):
        s.session_lines(["unit U = 2 in;"])
    assert (s.mounted(), s.model_cells) == stood
    # the model stands through a remount and through a mount line
    assert s.remount_line("remount") == "remounted: /lib, /authors, /more"
    assert _texts(s.run("/years/* @| count")) == ["3"]
    # a query after mount lines is a query, as before; `def` alone is
    # the table's
    said, rest = s.session_lines(["mount more=?", "/more/books/* @| count"])
    assert rest == ["/more/books/* @| count"]
    assert said == ["mounted: /lib, /authors, /more (read again: /lib, /authors)"]
    assert _texts(s.run("/titles/* @| count")) == ["3"]
    assert s.model_cell("/lib/books/*") is None
    assert s.model_cell("def &x: /lib/books/*;") is None

    # a model's units with no source at all
    bare = Session()
    assert bare.session_lines(["unit U = 1.75 in;"]) == ([], [])
    assert _texts(bare.run('= 2U | convert("in")')) == ["3.5 in"]

    # the mount lines that stand together are one mount, as a file's
    # cell of them is: each applied by itself, the second dropped the
    # first, an apex mount
    both = Session()
    said, rest = both.session_lines(
        ["mount shelf.json", "mount authors=authors.csv", "/* | :name"]
    )
    assert said == ["mounted: /shelf, /authors"]
    assert rest == ["/* | :name"]


def test_kernel_takes_a_model_cell(fresh_kernel, tmp_path):
    """The kernel's cell: the model cell says where its sources stand
    and what it defined, the cells after it read its declarations, and
    a cell that is refused is one line under the refusal's code."""
    _shelf(tmp_path)

    def said(out):
        return "".join(
            o["content"].get("text", "") or o["content"].get("data", {}).get("text/plain", "")
            for o in out
        )

    status, _ = run_cell(fresh_kernel, f"%python\nimport os\nos.chdir({str(tmp_path)!r})")
    assert status == "ok"
    status, out = run_cell(fresh_kernel, MODEL_CELL)
    assert status == "ok", out
    assert said(out) == "mounted: /lib, /authors\ndefined: &old\n"
    status, out = run_cell(fresh_kernel, "/years/* | ::")
    assert status == "ok" and said(out).split() == ["1320", "1605", "1808"]
    status, out = run_cell(fresh_kernel, '= 2U | convert("in")')
    assert status == "ok" and said(out) == "3.5 in"
    status, out = run_cell(
        fresh_kernel, "mount other=shelf.json;\nref /other/books/*::year --> /nowhere/x;"
    )
    assert status == "error"
    error = [o["content"] for o in out if o["msg_type"] == "error"][0]
    assert error["evalue"].startswith(
        "reading the model: ref target 'nowhere' names nothing"
    )
    status, out = run_cell(fresh_kernel, "/* | :name")
    assert status == "ok" and said(out).split() == ["lib", "authors", "years"]
