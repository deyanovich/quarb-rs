"""The complete ``qua`` command of the Quarb engine.

``pip install quarb-full`` installs ``qua`` as a console script; the
engine is this package's extension module, loaded by the Python the
wheel was installed into. So the command runs wherever that Python
runs (a virtual environment, uv, conda, a distribution's own
Python), and its command libraries (``np:``, ``pd:``, ``sp:``,
``sklearn:``, ``morph:``) import the packages of that same
installation.

The command is also ``python -m quarb_full``. For Python bindings
(``import quarb``) install the base ``quarb`` package.
"""

import signal
import sys


def main(argv=None):
    """Run ``qua`` with ``argv`` (default: the command line's
    arguments) and return its exit status."""
    from . import _qua

    # Ctrl-C ends the command as it ends a program. Python's own
    # handler waits for the interpreter to run again, which it does
    # not while the engine runs.
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    args = ["qua"] + list(sys.argv[1:] if argv is None else argv)
    return _qua.run(args, [sys.executable, "-m", "quarb_full"], _qua.__file__)


__all__ = ["main"]
