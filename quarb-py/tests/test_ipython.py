"""The %quarb magics, driven through a real InteractiveShell."""
import sqlite3

import pytest

ipython = pytest.importorskip("IPython")
from IPython.testing.globalipapp import get_ipython  # noqa: E402


@pytest.fixture(scope="module")
def the_shell():
    # (the test shell starts once: a second call answers None)
    sh = get_ipython()
    sh.run_line_magic("load_ext", "quarb.ipython")
    return sh


@pytest.fixture
def shell(the_shell):
    """The shell, its notebook's session new for each test: a session
    holds one set of sources, named mounts add up in it, and no line
    takes one away, so what one test mounted would stand in the
    next."""
    the_shell.run_line_magic("reload_ext", "quarb.ipython")
    return the_shell


def test_mount_and_query(shell, tmp_path_factory):
    tmp = tmp_path_factory.mktemp("nb")
    db = tmp / "shop.db"
    con = sqlite3.connect(db)
    con.executescript(
        """
        CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT,
                             artist_id INTEGER REFERENCES artists(id));
        INSERT INTO artists VALUES (1, 'Holst');
        INSERT INTO tracks VALUES (1, 'Jupiter', 1);
        """
    )
    con.commit()
    con.close()
    shell.run_line_magic("quarb_mount", str(db))
    r = shell.run_line_magic("quarb", "/tracks/1::artist_id-->::name")
    assert r.values == ["Holst"]
    # a query closing in a drawing renders rich, as a table does
    r = shell.run_line_magic("quarb", "/tracks/* @| tree(-d=0 -k)")
    html = r._repr_html_()
    assert "quarb-tree" in html and "expand all" in html and "<details" in html
    assert repr(r).startswith("/ <database>")
    r = shell.run_line_magic("quarb", "/tracks/*::artist_id @| histogram")
    assert "quarb-histogram" in r._repr_html_()
    assert "█" in repr(r)


def test_cell_magic_records_and_df(shell, tmp_path_factory):
    tmp = tmp_path_factory.mktemp("nb2")
    lab = tmp / "lab.kaiv"
    lab.write_text(
        ".!kaiv 1\n\n[/@hosts]\nname=web-01\n!float:W\ndraw=142.5\n[]\n\n"
        "[/@hosts]\nname=db-01\n!float:W\ndraw=290\n[]\n"
    )
    shell.run_line_magic("quarb_mount", str(lab))
    r = shell.run_cell_magic(
        "quarb", "", '/@hosts/* | %(name = /name::; draw = ::draw) @| pretty'
    )
    assert [rec["name"] for rec in r.records] == ["web-01", "db-01"]
    assert "table" in r._repr_html_()
    pd = pytest.importorskip("pandas")
    df = r.df_magnitudes()
    assert list(df["draw"]) == [142.5, 290.0]
    # Typed objects survive in the plain frame.
    assert str(r.df["draw"][0]) == "142.5 W"


def test_cross_cell_defs(shell, tmp_path_factory):
    tmp = tmp_path_factory.mktemp("nbdefs")
    (tmp / "crew.json").write_text(
        '{"crew": [{"name": "Ada", "born": "1881-12-25"}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "crew.json"))
    # A defs-only cell extends the fragment table...
    r = shell.run_cell_magic(
        "quarb", "",
        "# Julian to Gregorian, 1900-1917\n"
        "def &gregorian: | tp('%Y-%m-%d') | $_ + '12d';",
    )
    assert r is None
    # ...and a later cell resolves the name. The fragment's tp()
    # yields a typed instant, which lands as a datetime.
    r = shell.run_cell_magic(
        "quarb", "", '/crew/* | %(::name; g = (::born | &gregorian))'
    )
    assert [rec["g"].date().isoformat() for rec in r.records] == ["1882-01-06"]


def test_the_magics_hold_one_session(shell, tmp_path_factory, capsys):
    """The notebook holds one session (the user's ruling of
    2026-12-01): `%quarb_mount` takes mount strings and follows the
    session's rules, and the mount statement is a line of `%quarb`.
    (Separate mount lines kept separate documents, and a cell chose
    one by name.)"""
    tmp = tmp_path_factory.mktemp("nb3")
    (tmp / "a.json").write_text('{"x": 1}')
    (tmp / "b.json").write_text('{"x": 2}')
    shell.run_line_magic("quarb_mount", f"{tmp}/a.json")
    assert shell.run_line_magic("quarb", "/x::").values == [1]
    # a second mount over the apex mount drops it, and says so
    capsys.readouterr()
    shell.run_line_magic("quarb_mount", f"{tmp}/b.json")
    said = capsys.readouterr().out
    assert "warning APEX_DROPPED (" in said, said
    assert shell.run_line_magic("quarb", "/x::").values == [2]
    # both under names
    shell.run_line_magic("quarb_mount", f"a={tmp}/a.json b={tmp}/b.json")
    ra = shell.run_line_magic("quarb", "/a/x::")
    rb = shell.run_cell_magic("quarb", "", "/b/x::")
    assert (ra.values, rb.values) == ([1], [2])
    # the statement, and `remount`, as lines of the query magic
    capsys.readouterr()
    assert shell.run_line_magic("quarb", f"mount c={tmp}/b.json") is None
    assert capsys.readouterr().out.strip() == "mounted: /a, /b, /c (read again: /a, /b)"
    (tmp / "b.json").write_text('{"x": 3}')
    assert shell.run_cell_magic("quarb", "", "remount") is None
    assert capsys.readouterr().out.strip() == "remounted: /a, /b, /c"
    assert shell.run_line_magic("quarb", "/c/x::").values == [3]
    # a cell's line names a resident session alone
    with pytest.raises(KeyError) as e:
        shell.run_cell_magic("quarb", "a", "/x::")
    assert "no resident session 'a'" in str(e.value)
    # a cell's leading lines that are the session's own, then its
    # query; `unmount` takes a named mount away
    capsys.readouterr()
    r = shell.run_cell_magic("quarb", "", "unmount c\n/* | :name")
    assert (
        capsys.readouterr().out.strip()
        == "unmounted: /c; mounted: /a, /b (read again: /a, /b)"
    )
    assert r.values == ["a", "b"]
    shell.run_line_magic("quarb", f"mount c={tmp}/b.json")
    # a Python variable reaches a mount through the mount magic's
    # line, which IPython fills in (the user's ruling of 2026-12-01);
    # the query magic's line is the query as written
    shell.user_ns["where"] = f"{tmp}/a.json"
    capsys.readouterr()
    shell.run_line_magic("quarb_mount", "d={where}")
    assert (
        capsys.readouterr().out.strip()
        == "mounted: /a, /b, /c, /d (read again: /a, /b, /c)"
    )
    # at the session's info level the fact is a diagnostic too
    shell.run_line_magic("quarb", "= 1 | session(--diagnostics=info)")
    capsys.readouterr()
    shell.run_line_magic("quarb_mount", f"e={tmp}/a.json")
    said = capsys.readouterr().out.strip().splitlines()
    assert said[0] == "mounted: /a, /b, /c, /d, /e (read again: /a, /b, /c, /d)"
    assert said[1].startswith("info SOURCES_REMOUNTED (e="), said
    assert said[1].endswith(
        "/a, /b, /c, /d read again: a line that changes the sources reads every source "
        "that stands"
    ), said
    assert shell.run_line_magic("quarb", "/d/x::").values == [1]


def test_completion_from_live_data(tmp_path):
    import quarb
    from quarb.session import Session

    p = tmp_path / "d.json"
    p.write_text('{"users":[{"name":"ada","addr":{"city":"x"}}],"meta":{"v":1}}')
    s = Session()
    s.mount(str(p))
    assert s.complete("/us", 3)[0] == ["users"]
    assert s.complete("/users/*/na", 11)[0] == ["name"]
    assert set(s.complete("/", 1)[0]) == {"meta", "users"}
    # Predicate-relative: the path inside [ ... ] hangs on the node.
    assert s.complete("/users/*[/na", 12)[0] == ["name"]
    assert s.complete("/users/*[/addr/ci", 17)[0] == ["city"]
    # No completion inside a literal or with no mount.
    assert s.complete('/users/*[::name = "a', 20)[0] == []
    assert Session().complete("/x", 2)[0] == []


def test_session_multimount_joins(tmp_path):
    import sqlite3
    from quarb.session import Session

    (tmp_path / "a.yaml").write_text("rows:\n  - k: x\n  - k: y\n")
    db = tmp_path / "b.db"
    con = sqlite3.connect(db)
    con.executescript("CREATE TABLE t(k TEXT, v INTEGER);"
                      "INSERT INTO t VALUES('x',1),('y',2);")
    con.commit(); con.close()
    s = Session()
    msg = s.mount(f"{tmp_path / 'a.yaml'} {db}")
    assert msg == "mounted: /a, /b"
    r = s.run("/b/t/* <=> /a/rows/*[::k = $$0::k] | %(k = $$1::k; v = ::v)")
    assert r.records == [{"k": "x", "v": 1}, {"k": "y", "v": 2}]


def test_a_line_reaches_the_engine_as_written(shell, tmp_path_factory):
    """`%quarb` opts out of IPython's `$name` and `{expr}`.

    The user's ruling of 2026-12-01 ("with any $ or brace lost,
    quarb would be of very limited use"). IPython fills both into
    a line magic's text from Python before the magic sees it: on
    0.75.0 `$_` became the text of the last output, `$$0` lost a
    dollar, `{2}` became 2, and `{name}` a Python variable.
    """
    tmp = tmp_path_factory.mktemp("nbline")
    (tmp / "teams.json").write_text(
        '{"teams": [{"name": "core", "members": ['
        '{"name": "ada", "level": 2}, {"name": "bo", "level": 1}]}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "teams.json"))
    # something for IPython's `_` to hold, and a name it would fill
    shell.run_cell("'zeno'", store_history=True)
    shell.user_ns["level"] = 2
    # the topic stays the topic
    r = shell.run_line_magic("quarb", "/teams/*/members/* | ::name | $_")
    assert r.values == ["ada", "bo"]
    # a quantifier's braces and the capsa's top
    r = shell.run_line_magic("quarb", "= .(1) | .($. + 1){2} | $.")
    assert r.values == [3]
    # the driver of a join keeps both its dollars
    r = shell.run_line_magic(
        "quarb",
        "/teams/*/members/* <=> /teams/*/members/*[::level = $$0::level] | $$1::name",
    )
    assert r.values == ["ada", "bo"]
    # and a brace that names a Python variable is the query's own
    # text: nothing is filled in
    r = shell.run_line_magic("quarb", "= '{level}'")
    assert r.values == ["{level}"]


def test_the_magics_label_the_queries_that_ran(shell, tmp_path_factory):
    """`&N`, `&_` and `&-N` in the magics, as on the Quarb kernel.

    The user's word of 2026-12-01: the query of `In [N]` is `&N`,
    the last query that ran `&_`. A cell that failed, a mount line
    and a cell of definitions take no number.
    """
    tmp = tmp_path_factory.mktemp("nblabels")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Argo", "oars": 50}, {"name": "Paralos", "oars": 170}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))

    def cell(code):
        done = shell.run_cell(code, store_history=True)
        assert done.error_in_exec is None, done.error_in_exec
        # the cell's number as the notebook shows it, `Out[N]`
        return max(shell.user_ns["Out"]), done.result

    n, r = cell("%quarb /ships/*[::oars > 100]")
    assert len(r.values) == 1
    # the last query that ran, and the query of that cell by number
    _, r = cell("%quarb &_ | ::name")
    assert r.values == ["Paralos"]
    _, r = cell(f"%quarb &{n} | ::oars")
    assert r.values == [170]
    # a cell magic takes its cell's number too
    m, r = cell("%%quarb\n/ships/* | ::name")
    assert r.values == ["Argo", "Paralos"]
    _, r = cell(f"%quarb &{m} @| count")
    assert r.values == [2]
    # two back from here: the cell magic's query again
    _, r = cell("%quarb &-2 @| count")
    assert r.values == [2]
    # a refused query takes no number: `&_` is still the count
    failed = shell.run_cell("%quarb /ships/* | nosuchcommand", store_history=True)
    assert failed.error_in_exec is not None
    _, r = cell("%quarb &_")
    assert r.values == [2]
    # several lines of one cell share its number: the cell's
    # fragment is the last of them that ran, as `Out[N]` is
    k, r = cell("%quarb /ships/1\n%quarb /ships/2 | ::name")
    assert r.values == ["Paralos"]
    _, r = cell(f"%quarb &{k}")
    assert r.values == ["Paralos"]


def test_a_query_reads_the_notebooks_variables(shell, tmp_path_factory):
    """`$,x` is the Python variable `x` unless a pushed name shadows it.

    The user's ruling of 2026-12-01: "converting anything useful,
    mapping python types to quarb (e.g. datetime to instant);
    DataFrame to quarb tables is also a great feature. Unconvertible
    value should be rejected appropriately (e.g. trying $,f for a
    function f should point to the environment form py:f)."
    """
    import datetime as dt
    import math

    tmp = tmp_path_factory.mktemp("nbnames")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Argo", "oars": 50}, {"name": "Paralos", "oars": 170}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))
    ns = shell.user_ns

    def q(query):
        return shell.run_line_magic("quarb", query).values

    def refused(query):
        with pytest.raises(ValueError) as e:
            shell.run_line_magic("quarb", query)
        return str(e.value)

    ns["least"] = 100
    assert q("/ships/*[::oars > $,least]::name") == ["Paralos"]
    # read when the query runs: the variable as it stands now
    ns["least"] = 10
    assert q("/ships/*[::oars > $,least]::name") == ["Argo", "Paralos"]
    # what crosses: a text, a float, a list, a dict as a record
    ns["port"] = "Iolcus"
    assert q("= $,port | upper") == ["IOLCUS"]
    ns["rate"] = 0.5
    assert q("= $,rate * 4") == [2.0]
    ns["crew"] = ["Jason", "Orpheus", "Atalanta"]
    assert q("= $,crew[2]") == ["Orpheus"]
    assert q("= $,crew") == [["Jason", "Orpheus", "Atalanta"]]
    ns["ship"] = {"name": "Argo", "oars": 50}
    assert q("= $,ship:oars + 1") == [51]
    # an instant and a duration
    ns["sailed"] = dt.datetime(2026, 12, 1, 12, 0, tzinfo=dt.timezone.utc)
    ns["watch"] = dt.timedelta(hours=4)
    assert q("= $,sailed + $,watch") == [
        dt.datetime(2026, 12, 1, 16, 0, tzinfo=dt.timezone.utc)
    ]
    # None is null, and it is a value the notebook has
    ns["nothing"] = None
    assert q("= $,nothing") == [None]

    # a pushed name wins, and the notebook's is not asked
    q("= 500 | ,least")
    assert q("/ships/*[::oars > $,least]::name") == []
    # the whole memory is the session's own: nothing of the notebook's
    assert q("= %,") == [{"least": 500}]

    # what is no value is refused toward its command
    ns["shout"] = lambda s: s.upper()
    why = refused("= $,shout")
    assert "the notebook's 'shout' is a function" in why and "'| py:shout'" in why
    ns["math"] = math
    why = refused("= $,math")
    assert "the notebook's 'math' is a module" in why and "'| py:math.NAME'" in why
    ns["Ship"] = type("Ship", (), {})
    why = refused("= $,Ship")
    assert "the notebook's 'Ship' is a class" in why and "'| py:Ship'" in why
    # a name neither holds: both places are named
    why = refused("= $,nowhere")
    assert "no value ',nowhere' in the session memory (it holds: least)" in why
    assert "the notebook has no 'nowhere'" in why


def test_an_earlier_answer_is_read_by_its_cell(shell, tmp_path_factory):
    """`$,_5` is the answer of cell 5, as a session push files it.

    One value as itself, several as their list (the user's "Agreed"
    of 2026-12-01). The table of outputs itself is refused toward
    that name: `$,Out[5]` would be the fifth output, a bracket after
    a session read being an ordinal.
    """
    tmp = tmp_path_factory.mktemp("nbout")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Argo", "oars": 50}, {"name": "Paralos", "oars": 170}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))

    def cell(code):
        done = shell.run_cell(code, store_history=True)
        assert done.error_in_exec is None, done.error_in_exec
        return max(shell.user_ns["Out"]), done.result

    n, _ = cell("%quarb /ships/* | ::name")
    _, r = cell(f"%quarb = $,_{n}")
    assert r.values == [["Argo", "Paralos"]]
    m, _ = cell("%quarb /ships/* @| count")
    _, r = cell(f"%quarb = $,_{m} + 1")
    assert r.values == [3]
    # a Python cell's answer the same way
    k, _ = cell("6 * 7")
    _, r = cell(f"%quarb = $,_{k} + 0")
    assert r.values == [42]
    failed = shell.run_cell(f"%quarb = $,Out[{k}]", store_history=True)
    why = str(failed.error_in_exec)
    assert "'$,Out' is the notebook's table of outputs" in why, why
    assert "'$,_5'" in why, why


def test_a_frame_crosses_as_a_table(shell, tmp_path_factory):
    """A DataFrame read as `$,name` is a Quarb table."""
    pd = pytest.importorskip("pandas")
    tmp = tmp_path_factory.mktemp("nbframe")
    (tmp / "fleet.json").write_text('{"ships": []}')
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))
    shell.user_ns["fleet"] = pd.DataFrame(
        {"name": ["Argo", "Paralos", "Salaminia"], "oars": [50, 170, 170]}
    )

    def q(query):
        return shell.run_line_magic("quarb", query).values

    # a table's readings: its rows, a column, a column's sum
    assert q("= $,fleet | rows | count") == [3]
    assert q("= $,fleet | :name") == [["Argo", "Paralos", "Salaminia"]]
    assert q("= $,fleet | :oars | sum") == [390]
    # and a table value shows as its grid on its own, as any does
    shown = shell.run_line_magic("quarb", "= $,fleet")._repr_html_()
    assert "<table" in shown and "Salaminia" in shown


def test_the_notebooks_functions_are_commands(shell, tmp_path_factory):
    """A function a cell defined is the command `| py:name`.

    The user's ruling of 2026-12-01 ("agreed with the py:
    environment"), from the load of the extension: the thread's
    value is the first parameter, operands the ones after it,
    options the keywords; after `@|` one call takes the stream.
    """
    tmp = tmp_path_factory.mktemp("nbfuncs")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Argo", "oars": 50}, {"name": "Paralos", "oars": 170}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))

    def q(query):
        return shell.run_line_magic("quarb", query).values

    shell.run_cell("def shout(s, mark='!'):\n    return s.upper() + mark\n")
    assert q("/ships/* | ::name | py:shout") == ["ARGO!", "PARALOS!"]
    assert q('/ships/* | ::name | py:shout("?")') == ["ARGO?", "PARALOS?"]
    assert q('/ships/* | ::name | py:shout(--mark=".")') == ["ARGO.", "PARALOS."]
    # one call over the stream
    shell.run_cell("def total(xs):\n    return sum(xs)\n")
    assert q("/ships/*::oars @| py:total") == [220]
    # a function defined again is read again: its new parameter is
    # known
    shell.run_cell(
        "def shout(s, mark='!', times=1):\n    return (s.upper() + mark) * times\n"
    )
    assert q("/ships/1 | ::name | py:shout(--times=2)") == ["ARGO!ARGO!"]
    # a variable of the notebook through a function of the notebook
    shell.user_ns["crew"] = ["Jason", "Orpheus", "Atalanta"]
    shell.run_cell("def longest(names):\n    return max(names, key=len)\n")
    assert q("= $,crew | py:longest") == ["Atalanta"]
    # a module the notebook imported, by its dotted name
    shell.run_cell("import math")
    assert q("= 16 | py:math.sqrt") == [4.0]
    # a name the notebook has not: said of the notebook
    with pytest.raises(ValueError) as e:
        shell.run_line_magic("quarb", "/ships/* | ::name | py:nosuch")
    assert "environment 'py'" in str(e.value), str(e.value)
    # a document mounted later stands in the same notebook
    (tmp / "ports.json").write_text('{"ports": [{"name": "Iolcus"}]}')
    shell.run_line_magic("quarb_mount", str(tmp / "ports.json"))
    assert q("/ports/* | ::name | py:shout") == ["IOLCUS!"]


def test_a_builtin_answers_where_the_notebook_has_no_such_name(shell, tmp_path_factory):
    """`| py:len`: a Python builtin under `py:`, as a cell resolves a name.

    The user's ruling of 2026-12-01 ("E2. yes but be careful with
    the context-dependent signature mapping to quarb's command
    anatomy, and also with kwargs being mapped by position and by
    option"). The callee goes through the one mapping every native
    callee has (spec: The stdin slot; Reflected commands): the
    input the first positional parameter unless `$_` places it, a
    parameter reached by position and by name, refused where it is
    filled both ways, a keyword-only one an option alone, and the
    default where a builtin shows no signature.
    """
    tmp = tmp_path_factory.mktemp("nbbuiltins")
    (tmp / "fleet.json").write_text(
        '{"ships": [{"name": "Paralos", "oars": 170}, {"name": "Argo", "oars": 50}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))

    def q(query):
        return shell.run_line_magic("quarb", query).values

    def refused(query):
        with pytest.raises(ValueError) as e:
            shell.run_line_magic("quarb", query)
        return str(e.value)

    # a positional-only parameter takes the input
    assert q('= "abc" | py:len') == [3]
    # no signature to read: the input is the first argument
    assert q("= @(3; 1; 2) | py:max") == [3]
    # an operand after the input
    assert q("= 2.567 | py:round(1)") == [2.6]
    # one parameter reached by position and by name
    assert q("= @(1; 2; 3) | py:sum(10)") == [16]
    assert q("= @(1; 2; 3) | py:sum(--start=10)") == [16]
    # and refused where it is filled both ways
    why = refused("= @(1; 2; 3) | py:sum(10; --start=10)")
    assert "'py:sum' takes 'start' once: it is operand 2 and --start= here" in why, why
    # `$_` places the input among the operands
    assert q("= 2 | py:pow(10; $_)") == [100]
    # after `@|` the stream is the value, and a keyword-only
    # parameter is an option
    assert q("/ships/*::name @| py:sorted") == ["Argo", "Paralos"]
    assert q("/ships/*::name @| py:sorted(--reverse=true)") == ["Paralos", "Argo"]
    # an option the function does not have is refused with its
    # signature
    why = refused('= "abc" | py:len(--obj="x")')
    assert "'py:len' has no option '--obj'" in why, why
    # the notebook's own name wins over the builtin, while it stands
    shell.run_cell("def len(x):\n    return 42\n")
    assert q('= "abc" | py:len') == [42]
    shell.run_cell("del len")
    assert q('= "abc" | py:len') == [3]
    # a name neither has
    why = refused('= "abc" | py:nosuchname')
    assert "the notebook has no 'nosuchname'" in why, why


def test_an_environment_not_mounted_names_the_notebooks_way(shell, tmp_path_factory):
    """An unmounted environment is a refusal, and says how one is mounted HERE.

    The user's ruling of 2026-12-01 (J1): the line said "not yet
    supported" of what is no promise, and pointed a notebook at a
    command line it does not have.
    """
    tmp = tmp_path_factory.mktemp("nbenv")
    (tmp / "fleet.json").write_text('{"ships": [{"name": "Argo"}]}')
    shell.run_line_magic("quarb_mount", str(tmp / "fleet.json"))
    with pytest.raises(ValueError) as e:
        shell.run_line_magic("quarb", "/ships/* | ::name | sh:tr(a; b)")
    why = str(e.value)
    assert why.startswith("refused: environment 'sh' is not mounted; in a notebook"), why
    assert "'| py:NAME' calls a function a cell defined" in why, why
    assert "mount_namespace('sh', MODULE)" in why, why
    assert "not yet supported" not in why and "command line" not in why, why
    # a command the notebook's Python lacks, and an option a function
    # does not take, are refusals too
    with pytest.raises(ValueError) as e:
        shell.run_line_magic("quarb", "/ships/* | ::name | py:nosuchname")
    assert str(e.value).startswith("refused: environment 'py': the notebook has no"), str(e.value)
    with pytest.raises(ValueError) as e:
        shell.run_line_magic("quarb", '= "abc" | py:len(--obj="x")')
    assert str(e.value).startswith("refused: 'py:len' has no option '--obj'"), str(e.value)


def test_a_refusal_is_shown_in_one_line(shell, tmp_path_factory, capsys):
    """What the engine refuses is shown as its one line: the frames a
    traceback printed above it were the magic's own and IPython's,
    forty lines of them. The cell fails as before, and the error is
    the ``ValueError`` it was."""
    tmp = tmp_path_factory.mktemp("plain")
    (tmp / "ships.json").write_text('{"ships": [{"name": "Argo"}]}')
    shell.run_line_magic("quarb_mount", str(tmp / "ships.json"))
    capsys.readouterr()
    for code in (
        "%quarb /ships/* | nosuchcommand",
        "%%quarb\n/ships/* | nosuchcommand",
        "%quarb_mount a=" + str(tmp / "nosuch.json"),
        "%quarb unmount nosuch",
    ):
        failed = shell.run_cell(code, store_history=True)
        error = failed.error_in_exec
        assert isinstance(error, ValueError), (code, error)
        assert type(error).__name__ == "ValueError"
        shown = capsys.readouterr()
        told = (shown.out + shown.err).strip().splitlines()
        assert told == [f"ValueError: {error}"], (code, told)
        assert "Traceback" not in shown.out + shown.err
    # a mistake in the cell's own Python keeps its traceback
    failed = shell.run_cell("1 / 0", store_history=True)
    shown = capsys.readouterr()
    assert isinstance(failed.error_in_exec, ZeroDivisionError)
    assert "Traceback" in shown.out + shown.err


def test_a_table_answer_is_the_frame_it_is(shell, tmp_path_factory):
    """`.df` of an answer that is one table (the user's ruling of
    2026-12-01, "that's not the expected behavior"): its rows and its
    columns. The table answered one value, the list of its rows, and
    the frame was one cell that held them; `.records` was empty."""
    import quarb

    tmp = tmp_path_factory.mktemp("table")
    (tmp / "shelf.json").write_text(
        '{"books": [{"title": "La divina commedia", "year": 1320, "pages": 798},'
        ' {"title": "Don Quixote", "year": 1605, "pages": 863},'
        ' {"title": "Faust", "year": 1808, "pages": 503}]}'
    )
    shell.run_line_magic("quarb_mount", str(tmp / "shelf.json"))
    r = shell.run_line_magic("quarb", "/books/* @| #")
    assert isinstance(r.table, quarb.Table)
    assert r.table.columns == ["title", "year", "pages"] and r.table.index == 0
    assert r.df.shape == (3, 3)
    assert list(r.df.columns) == ["title", "year", "pages"]
    assert list(r.df["year"]) == [1320, 1605, 1808]
    assert list(r.df.index) == [0, 1, 2]
    assert r.records == [
        {"title": "La divina commedia", "year": 1320, "pages": 798},
        {"title": "Don Quixote", "year": 1605, "pages": 863},
        {"title": "Faust", "year": 1808, "pages": 503},
    ]
    assert r.df_magnitudes().shape == (3, 3)
    # the value is still the list of its rows
    assert r.values == [r.records] and len(r) == 1
    # an indexed table: its labels are the frame's index
    r = shell.run_line_magic("quarb", "/books/* @| # | #(-i=:title)")
    assert r.table.index == 1 and r.table.columns == ["title", "year", "pages"]
    assert list(r.df.index) == ["La divina commedia", "Don Quixote", "Faust"]
    assert list(r.df.columns) == ["year", "pages"]
    assert r.df.loc["Faust", "year"] == 1808
    # a table with no header: its rows are lists
    r = shell.run_line_magic("quarb", "= #(@(1; 2); @(3; 4))")
    assert r.table.columns is None and r.df.shape == (2, 2)
    assert r.df.values.tolist() == [[1, 2], [3, 4]] and r.records == []
    # a table that holds no row keeps its columns
    r = shell.run_line_magic("quarb", "/books/*[::year > 3000] @| #(--header=@(title; year))")
    assert r.table == [] and r.table.columns == ["title", "year"]
    assert list(r.df.columns) == ["title", "year"] and r.df.shape == (0, 2)
    # an answer of records, and one of plain values, as they were
    r = shell.run_line_magic("quarb", "/books/* | %(t = ::title; y = ::year)")
    assert r.table is None and r.df.shape == (3, 2)
    r = shell.run_line_magic("quarb", "/books/*::year")
    assert r.table is None and list(r.df["value"]) == [1320, 1605, 1808]


def test_the_magics_take_a_model_cell(shell, tmp_path_factory, capsys, monkeypatch):
    """A `%%quarb` cell that opens with a statement of a model is a
    model cell (the user's ruling of 2026-12-02, "AS8: (b)"), as the
    Quarb kernel's cell and a `.quai` file's are; a statement on a
    `%quarb` line is a model cell of one line."""
    import json

    tmp = tmp_path_factory.mktemp("model")
    (tmp / "shelf.json").write_text(json.dumps({"books": [
        {"title": "La divina commedia", "year": 1320},
        {"title": "Don Quixote", "year": 1605},
        {"title": "Faust", "year": 1808},
    ]}))
    monkeypatch.chdir(tmp)
    capsys.readouterr()
    answered = shell.run_cell_magic(
        "quarb", "",
        "mount lib=shelf.json\n"
        "unit U = 1.75 in;\n"
        "node /years/year: /lib/books/*::year @| unique;\n"
        "def &old: /lib/books/*[::year < 1700];\n",
    )
    assert answered is None
    assert capsys.readouterr().out == "mounted: /lib\ndefined: &old\n"
    assert shell.run_line_magic("quarb", "/years/* | ::").values == [1320, 1605, 1808]
    assert shell.run_line_magic("quarb", "&old @| count").values == [2]
    # a statement on a line
    assert shell.run_line_magic("quarb", "unit shelf = 6 U;") is None
    assert capsys.readouterr().out == ""
    r = shell.run_line_magic("quarb", '= 1shelf | convert("in")')
    assert [str(v) for v in r.values] == ["10.5 in"]
    # a cell that is refused leaves the session as it was, and is
    # told in one line
    with pytest.raises(ValueError, match="reading the model: ref target 'nowhere'"):
        shell.run_cell_magic(
            "quarb", "",
            "mount other=shelf.json;\nref /other/books/*::year --> /nowhere/x;\n",
        )
    assert shell.run_line_magic("quarb", "/* | :name").values == ["lib", "years"]


def test_a_frames_index_is_the_tables_both_ways(shell, tmp_path_factory):
    """A DataFrame's own index arrives as the table's index, wherever
    the frame comes from, and a table's index goes out as the frame's
    in `.df` (the user's rulings of 2026-12-02, "AS5: yes" and "AS12:
    (b)"); a MultiIndex is a composite index, a level a column. (The
    labels arrived as a plain first column, and the frame that came
    back had lost its index.)"""
    pd = pytest.importorskip("pandas")
    tmp = tmp_path_factory.mktemp("index")
    (tmp / "shelf.json").write_text('{"books": []}')
    shell.run_line_magic("quarb_mount", str(tmp / "shelf.json"))
    shelf = pd.DataFrame(
        {"title": ["La divina commedia", "Don Quixote", "Faust"],
         "year": [1320, 1605, 1808], "pages": [798, 863, 503]}
    ).set_index("title")
    shell.user_ns["shelf"] = shelf

    def q(query):
        return shell.run_line_magic("quarb", query)

    # inward: the labels are the table's index, looked up by label
    r = q("= $,shelf")
    assert r.table.index == 1 and r.table.columns == ["title", "year", "pages"]
    assert q('= $,shelf[["Faust"]] | :year').values == [1808]
    # outward: the frame it was
    assert r.df.index.name == "title" and list(r.df.columns) == ["year", "pages"]
    assert r.df.equals(shelf)
    # an index with no name is `index`, as pandas names it
    plain = shelf.rename_axis(None)
    shell.user_ns["plain"] = plain
    assert q("= $,plain").table.columns == ["index", "year", "pages"]
    # a default index is no index
    shell.user_ns["flat"] = shelf.reset_index()
    r = q("= $,flat")
    assert r.table.index == 0 and list(r.df.index) == [0, 1, 2]
    # a MultiIndex: a composite index, its levels the leading columns
    by = pd.DataFrame(
        {"author": ["Dante", "Cervantes", "Goethe", "Goethe"],
         "part": [1, 1, 1, 2], "pages": [798, 863, 239, 264]}
    ).set_index(["author", "part"])
    shell.user_ns["by"] = by
    r = q("= $,by")
    assert r.table.index == 2 and r.table.columns == ["author", "part", "pages"]
    assert q('= $,by[["Goethe"; 2]] | :pages').values == [264]
    assert list(r.df.index.names) == ["author", "part"] and r.df.equals(by)
    # a labelled Series: its labels the index of its one column
    shell.user_ns["pages"] = shelf["pages"]
    r = q("= $,pages")
    assert r.table.index == 1 and r.table.columns == ["title", "pages"]
    assert r.df.loc["Faust", "pages"] == 503
    # every frame that arrives brings its index (the user's ruling of
    # 2026-12-02, "AS12: (b), this round"): a function's answer as a
    # variable does
    shell.run_cell("def the_shelf(_):\n    return shelf\n")
    r = q("= 1 | py:the_shelf")
    assert r.table.index == 1 and r.df.equals(shelf)
    assert q('= 1 | py:the_shelf | $_[["Don Quixote"]] | :pages').values == [863]
