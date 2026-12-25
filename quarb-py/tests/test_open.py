"""quarb.open() dispatch and translate() — self-contained fixtures."""
import sqlite3
import quarb


def test_sqlite_fk_walk(tmp_path):
    db = tmp_path / "shop.db"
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
    d = quarb.open(str(db))
    assert d.values("/tracks/1::artist_id-->::name") == ["Holst"]


def test_kaiv_units(tmp_path):
    doc = tmp_path / "lab.kaiv"
    doc.write_text(".!kaiv 1\n\n!float:W\n/host::draw=142.5\n")
    d = quarb.open(str(doc))
    (q,) = d.values("/host::draw")
    assert (q.magnitude, q.written) == (142.5, "142.5 W")
    assert d.values("/host[::draw > 0.2kW]::draw") == []
    assert len(d.values("/host[::draw > 0.1kW]::draw")) == 1


def test_fs_and_code(tmp_path):
    (tmp_path / "a.py").write_text("def one():\n    return 1\n\ndef two():\n    return 2\n")
    (tmp_path / "note.txt").write_text("x" * 2048)
    d = quarb.open(str(tmp_path))
    assert d.values("//note.txt[:::size > 1kB]:name") == ["note.txt"]
    c = quarb.open(str(tmp_path / "a.py"))
    assert c.values("//function_definition @| count") == [2]


def test_fs_graft_grafts(tmp_path):
    (tmp_path / "cfg.json").write_text('{"port": 8080}')
    d = quarb.open(str(tmp_path), graft=True)
    assert d.values("/cfg.json/port::") == [8080]


def test_descend_is_retired(tmp_path):
    # the pre-0.24 spelling refuses with the pointer at graft=
    import pytest

    with pytest.raises(ValueError, match="graft=True"):
        quarb.open(str(tmp_path), descend=True)


def test_translate():
    assert quarb.translate(".users[].name", "jq")
    assert quarb.translate("SELECT name FROM t WHERE age > 30", "sql")
    assert quarb.translate("//book/title", "xpath")


def test_translate_lenient():
    """`lenient=True` is the command line's --lenient: the nearest
    Quarb construct, each divergence a warning; without it the
    refusal is the one coded line, naming the flag where it helps."""
    import pytest

    with pytest.raises(ValueError) as refused:
        quarb.translate(".events | sort_by(.ms) | .[0].id", "jq")
    line = str(refused.value)
    assert line.startswith("error SORT_NOT_TRANSLATED (jq): "), line
    assert line.endswith("Or pass --lenient: man SORT_NOT_TRANSLATED"), line
    with pytest.warns(UserWarning, match=r"LENIENT_TRANSLATION \(jq\): sort_by: a null key"):
        q = quarb.translate(".events | sort_by(.ms) | .[0].id", "jq", lenient=True)
    assert q == "/events/* @| sort_by(/ms::) @| [1] | (/id::)"
    # XPath: a relative path read from the root
    with pytest.raises(ValueError, match=r"^error PATH_NOT_TRANSLATED \(xpath\)"):
        quarb.translate("book/title", "xpath")
    with pytest.warns(UserWarning, match=r"LENIENT_TRANSLATION \(xpath\)"):
        assert quarb.translate("book/title", "xpath", lenient=True)
    # a filter that needs no leniency translates the same, in silence
    import warnings

    with warnings.catch_warnings():
        warnings.simplefilter("error")
        assert quarb.translate(".users[].name", "jq", lenient=True) == quarb.translate(
            ".users[].name", "jq"
        )
        # SQL takes the flag and has no lenient form
        sql = "SELECT name FROM t WHERE age > 30"
        assert quarb.translate(sql, "sql", lenient=True) == quarb.translate(sql, "sql")
    # under the flag a construct the lenient translator refuses too
    # is told without the pointer to the flag
    with pytest.raises(ValueError) as refused:
        quarb.translate(".a | group_by(.k)", "jq", lenient=True)
    assert "Or pass --lenient" not in str(refused.value), str(refused.value)


def test_mount_cross_source_join(tmp_path):
    import sqlite3
    import quarb

    (tmp_path / "fleet.yaml").write_text(
        "hosts:\n  - name: web-01\n    role: web\n  - name: db-01\n    role: db\n"
    )
    db = tmp_path / "cmdb.db"
    con = sqlite3.connect(db)
    con.executescript(
        "CREATE TABLE hosts(name TEXT, owner TEXT);"
        "INSERT INTO hosts VALUES('web-01','ops'),('db-01','dba');"
    )
    con.commit(); con.close()
    d = quarb.mount([str(tmp_path / "fleet.yaml"), str(db)])
    assert d.values("/*") == ["/fleet", "/cmdb"]
    rows = d.records(
        "/cmdb/hosts/* <=> /fleet/hosts/*[/name:: = $$0::name] "
        "| %(host = $$1/name::; owner = ::owner)"
    )
    assert rows == [
        {"host": "web-01", "owner": "ops"},
        {"host": "db-01", "owner": "dba"},
    ]
    # A single-path mount() just opens (keeps typed rendering).
    single = quarb.mount([str(db)])
    assert single.values("/hosts/1::owner") == ["ops"]
    # Colliding stems are refused.
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "cmdb.db").write_bytes((db).read_bytes())
    try:
        quarb.mount([str(db), str(tmp_path / "sub" / "cmdb.db")])
        assert False, "expected a stem-collision error"
    except ValueError as e:
        assert "the root holds 'cmdb' already" in str(e)


def test_highlight_binding():
    import re
    import quarb

    h = quarb.highlight('/x/*[::v > 0.2kW] | rec("a", ::b) @| count')
    # ANSI escapes present, and stripping them yields the source.
    assert "\x1b[" in h
    plain = re.sub(r"\x1b\[[0-9;]*m", "", h)
    assert plain == '/x/*[::v > 0.2kW] | rec("a", ::b) @| count'
    # keywords and strings are wrapped.
    assert "\x1b[1;36mrec\x1b[0m" in h
    assert "\x1b[1;36mcount\x1b[0m" in h
    assert '\x1b[32m"a"\x1b[0m' in h


SHELF_XML = """<shelf>
  <scroll pages="24">Iliad</scroll>
  <scroll pages="24">Odyssey</scroll>
  <scroll pages="1">Theogony</scroll>
</shelf>
"""


def test_a_node_comes_back_under_its_whole_locator(tmp_path):
    """Three elements of one name are three locators, as the command
    line prints them. ``open`` and ``mount`` rendered a node by the
    names on its path alone (the opener's own renderer was dropped),
    so the three came back as ``/shelf/scroll`` three times, where
    ``load`` answered ``[1]``, ``[2]``, ``[3]``. On 0.77.0 too."""
    xml = tmp_path / "shelf.xml"
    xml.write_text(SHELF_XML)
    csv = tmp_path / "ships.csv"
    csv.write_text("leader,ships\nNestor,90\nDiomedes,80\n")
    whole = ["/shelf/scroll[1]", "/shelf/scroll[2]", "/shelf/scroll[3]"]
    assert quarb.load(str(xml)).values("/shelf/scroll") == whole
    assert quarb.open(str(xml)).values("/shelf/scroll") == whole
    assert quarb.open(str(xml)).nodes("/shelf/scroll") == whole
    assert quarb.open(str(xml)).lines("/shelf/scroll") == whole
    assert quarb.open(str(csv)).values("/row") == ["/row[1]", "/row[2]"]
    # several sources: the mount's name, then the source's own locator
    both = quarb.mount([str(xml), str(csv)])
    assert both.values("/shelf/shelf/scroll") == [
        "/shelf/shelf/scroll[1]",
        "/shelf/shelf/scroll[2]",
        "/shelf/shelf/scroll[3]",
    ]
    assert both.values("/ships/row") == ["/ships/row[1]", "/ships/row[2]"]
    # a locator names one node: read again as a query it finds that one
    for locator in whole:
        assert quarb.open(str(xml)).values(locator) == [locator]


def test_no_refusal_prints_a_secret(tmp_path, monkeypatch):
    """A target that is refused reaches Python with what is secret in
    it masked: every `ValueError` of the module is raised in one
    place, through the engine's mask. (Through 0.79.0 an opener's
    refusal reached a notebook's cell as written, the password with
    it; the review of 2026-12-17, front ends B2.)"""
    import pytest

    # nothing on the network is reached: each target is refused
    # where it is mounted, or is a file that is not there
    monkeypatch.setenv("QUARB_OFFLINE", "1")
    monkeypatch.chdir(tmp_path)
    (tmp_path / "shelf.json").write_text('{"books": []}')
    secret = "MadeUp7x"
    for target in [
        f"neo4j://virgil:{secret}@127.0.0.1:1/db",
        f"neo4j://virgil:Zq#{secret}@127.0.0.1:1/db",
        f"http://virgil:{secret}@127.0.0.1:1/x.json",
        f"host=127.0.0.1 port=1 user=virgil password={secret} dbname=x",
        f"shelf.json?password={secret}",
        f"shelf.json?kee={secret}",
        f"azz://127.0.0.1:1/c?sig={secret}",
    ]:
        with pytest.raises(ValueError) as refused:
            quarb.open(target)
        said = str(refused.value)
        assert secret not in said, said
        assert "Zq" not in said, said
        with pytest.raises(ValueError) as refused:
            quarb.mount([f"a--b={target}", "shelf.json"])
        said = str(refused.value)
        assert secret not in said, said
        assert "Zq" not in said, said
