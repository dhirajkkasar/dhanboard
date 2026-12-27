"""The Python app's server for the timings, as the parity recorders run it: the Keychain, which
statement passwords come from, stands in by the test suite's empty one, so imports work on Linux.

Run from the Python app's backend folder:
  PYTHONPATH=/path/to/tools/bench:. .venv/bin/python -m py_server PORT
"""
import sys

import uvicorn

from app.api import dependencies
from app.main import app
from tests.inbox_fakes import FakeSecretStore

app.dependency_overrides[dependencies.get_secret_store] = lambda: FakeSecretStore()

if __name__ == "__main__":
    uvicorn.run(app, host="127.0.0.1", port=int(sys.argv[1]), log_level="warning")
