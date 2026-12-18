# SPDX-License-Identifier: MIT
"""kit::mem::copy copies as copy_from_slice does (tests/mem_host.rs), with overflow checks and debug assertions."""
from pathlib import Path
import subprocess
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from host import build as host_build  # noqa: E402

result = subprocess.run([host_build('mem_host')], capture_output=True, text=True, timeout=300)
if result.returncode or result.stdout != 'OK\n':
    sys.exit(result.stdout+result.stderr)
print('mem copy OK')
