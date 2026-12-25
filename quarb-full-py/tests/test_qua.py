"""The hosted ``qua`` (ruling 2026-11-21): the console script of the
quarb-full wheel, whose Python loads the engine as an extension
module. The engine's own tests run the native program; these hold
what the hosting could change, each against the installed command
(``scripts/full-tests.sh`` builds the wheel and installs it).
"""

import os
import signal
import sqlite3
import subprocess
import sys
import time

import pytest

from quarb_full import _qua

BIN = os.path.dirname(sys.executable)
QUA = os.path.join(BIN, "qua")


def qua(*args, stdin="", cwd=None, env=None, command=None):
    """Run the installed command; answer (exit status, stdout, stderr)."""
    done = subprocess.run(
        (command or [QUA]) + list(args),
        input=stdin.encode(),
        capture_output=True,
        cwd=cwd,
        env=env,
        timeout=120,
    )
    return done.returncode, done.stdout.decode(), done.stderr.decode()


def answer(*args, **kw):
    """The standard output of a run that must succeed."""
    code, out, err = qua(*args, **kw)
    assert code == 0, (args, code, err)
    return out


@pytest.fixture
def books(tmp_path):
    path = tmp_path / "books.json"
    path.write_text(
        '{"books":[{"title":"Anna Karenina","price":10},{"title":"Iliad","price":7}]}'
    )
    return path


def test_the_command_is_the_console_script_of_this_install():
    with open(QUA) as f:
        script = f.read()
    assert "from quarb_full import main" in script
    assert os.path.realpath(_qua.__file__).startswith(
        os.path.realpath(sys.prefix) + os.sep
    )


def test_the_version_flag_and_the_root_word():
    first = f"qua {_qua.__version__}"
    assert answer("--version").strip() == first
    lines = answer("version").splitlines()
    assert lines[0] == first
    assert "adapters: all" in lines
    assert (
        "Python libraries: morph: np: pd: sklearn: sp:, and python: mounts" in lines
    )


def test_the_arguments_reach_the_command(books, tmp_path):
    assert answer("/a::", stdin='{"a": 7}') == "7\n"
    assert answer("/books/*[::price > 8]::title", str(books)) == "Anna Karenina\n"
    assert answer("= 6 * 7") == "42\n"
    # one argument with spaces and both quotes in it
    assert answer("= \"a b\" ++ \"'c\"") == "a b'c\n"
    # an argument that is no UTF-8 goes through as bytes
    odd = os.path.join(os.fsencode(str(tmp_path)), b"caf\xe9.json")
    with open(odd, "wb") as f:
        f.write(b'{"a": 1}')
    done = subprocess.run([os.fsencode(QUA), b"/a::", odd], capture_output=True)
    assert (done.returncode, done.stdout) == (0, b"1\n"), done.stderr


def test_python_dash_m_is_the_command():
    assert answer("= 6 * 7", command=[sys.executable, "-m", "quarb_full"]) == "42\n"
    assert (
        answer("--version", command=[sys.executable, "-m", "quarb_full"]).strip()
        == f"qua {_qua.__version__}"
    )


def test_an_sqlite_file(tmp_path):
    path = tmp_path / "lib.db"
    c = sqlite3.connect(path)
    c.execute("create table books (title text, price real)")
    c.executemany(
        "insert into books values (?, ?)",
        [("Anna Karenina", 10), ("Iliad", 7), ("Resurrection", 12)],
    )
    c.commit()
    c.close()
    assert (
        answer('/books/*[::price > 8]::title @| join(" ")', str(path))
        == "Anna Karenina Resurrection\n"
    )


def test_the_exit_status_and_the_error_line(tmp_path):
    code, out, err = qua("= 1 +")
    assert code == 1 and out == "" and err.startswith("error SYNTAX (query)"), err
    code, out, err = qua("/a::", str(tmp_path / "nosuch.json"))
    # (a source that cannot be opened has its code at the mount, and
    # the line names the mount as written; until 0.80 it was "Error:
    # reading …" with the cause on lines under it)
    assert code == 1 and err.startswith(
        "error SOURCE_NOT_OPENED (mount): mount '"
    ), err
    assert "nosuch.json': reading " in err and err.count("\n") == 1, err
    code, out, err = qua("--nosuch")
    assert code == 2 and "unexpected argument '--nosuch'" in err, err
    # the usage names the command, not the interpreter or the module
    assert "Usage: qua " in err, err
    for text in (out, err):
        assert "Traceback" not in text


def test_what_was_written_is_flushed():
    # no newline at the end of the help's last line, a long answer
    code, out, err = qua("--help")
    assert code == 0 and out.startswith("Structure-aware query CLI"), out[:80]
    assert out.endswith("\n") and "Usage: qua " in out
    lines = answer("= @(1..20000) | ...").splitlines()
    assert (len(lines), lines[0], lines[-1]) == (20000, "1", "20000")


def test_a_closed_pipe_ends_the_command_quietly():
    p = subprocess.Popen(
        [QUA, "= @(1..200000) | ..."],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    assert p.stdout.readline() == b"1\n"
    p.stdout.close()
    err = p.stderr.read()
    code = p.wait(timeout=60)
    # by the signal, as the program ends; nothing said
    assert code == -signal.SIGPIPE, (code, err)
    assert err == b"", err


def test_sigint_ends_a_waiting_command():
    # standard input never ends: the command waits in the engine,
    # where Python's own handler would not be run
    r, w = os.pipe()
    p = subprocess.Popen(
        [QUA, "/a::"], stdin=r, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    os.close(r)
    time.sleep(1.0)
    started = time.monotonic()
    p.send_signal(signal.SIGINT)
    code = p.wait(timeout=30)
    took = time.monotonic() - started
    os.close(w)
    err = p.stderr.read()
    assert code == -signal.SIGINT, (code, err)
    assert took < 5, took
    assert b"Traceback" not in err and b"KeyboardInterrupt" not in err, err


def test_the_resident_session_starts_itself_again(books, tmp_path):
    # the session is `python -m quarb_full --resident-serve …`: its
    # own file is the interpreter's, so the host names the command
    runtime = tmp_path / "run"
    runtime.mkdir(mode=0o700)
    env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime), QUARB_LOCALE="C")
    args = ["--resident", "--resident-ttl", "3"]
    code, out, err = qua(*args, "/books/*[1]::title", "books.json", cwd=books.parent, env=env)
    assert (code, out) == (0, "Anna Karenina\n"), err
    assert "resident session starting" in err, err
    code, out, err = qua(*args, "/books/*[2]::title", "books.json", cwd=books.parent, env=env)
    assert (code, out) == (0, "Iliad\n"), err
    assert "resident session starting" not in err, err
    note = next(runtime.glob("quarb-*.session")).read_text()
    assert "\nargs --resident --resident-ttl 3 books.json\n" in note, note


def test_a_python_module_runs_in_this_interpreter(tmp_path):
    (tmp_path / "helpers.py").write_text(
        "import sys\n\n\ndef whoami(x):\n    return sys.prefix\n"
    )
    out = answer("= 1 | py:whoami", "py=python:./helpers.py", cwd=tmp_path)
    assert out.strip() == sys.prefix
    # an active virtualenv of another installation adds nothing here:
    # the interpreter is this one, with its own packages
    (tmp_path / "helpers.py").write_text(
        "import sys\n\n\ndef paths(x):\n    return [p for p in sys.path if 'elsewhere' in p]\n"
    )
    elsewhere = tmp_path / "elsewhere"
    v = f"python{sys.version_info[0]}.{sys.version_info[1]}"
    (elsewhere / "lib" / v / "site-packages").mkdir(parents=True)
    env = dict(os.environ, VIRTUAL_ENV=str(elsewhere))
    out = answer("= 1 | py:paths", "py=python:./helpers.py", cwd=tmp_path, env=env)
    assert out.strip() == "@()", out


def test_the_command_libraries():
    assert answer("= @(1; 2; 3; 10) | np:mean") == "4.0\n"
    assert answer("= @(1; 2; 3; 10) @| sp:describe(--digits=3) | :mean") == "4.0\n"
    assert answer("= @(3; 1; 2) | pd:Series | pd:sum") == "6\n"
