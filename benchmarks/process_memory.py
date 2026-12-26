"""Peak memory counters for one benchmark subprocess."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def measured_output(cmd, stdin=None):
    """Drain stdout and measure peak MiB, excluding the Python parent's heap."""
    # Linux wait4 may include the resident set inherited at fork. GNU time
    # forks from a smaller process without the driver's retained inputs.
    linux = sys.platform.startswith("linux")
    with tempfile.TemporaryDirectory() as tmp:
        report = Path(tmp, "rss")
        measure = ["/usr/bin/time", "-f", "%M", "-o", report, "--", *cmd] if linux else cmd
        with subprocess.Popen(measure, stdin=stdin, stdout=subprocess.PIPE) as child:
            output = child.stdout.read()
            _, peak = wait_usage(child)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, cmd)
            if linux:
                kib = int(report.read_text().strip())
                peak = kib / 1024 if kib > 0 else None
            return output, peak


def windows_peak_mb(process):
    """Peak working set of the child, using the original handle after exit."""
    import ctypes as ct
    from ctypes import wintypes as wt

    class Counters(ct.Structure):
        # PROCESS_MEMORY_COUNTERS: two DWORDs followed by eight SIZE_Ts.
        _fields_ = [("cb", wt.DWORD), ("faults", wt.DWORD),
                    ("peak", ct.c_size_t), ("rest", ct.c_size_t * 7)]

    handle = getattr(process, "_handle", None)
    if handle is None:
        return None
    try:
        read = ct.WinDLL("kernel32").K32GetProcessMemoryInfo
        read.argtypes = [wt.HANDLE, ct.POINTER(Counters), wt.DWORD]
        read.restype = wt.BOOL
        counters = Counters(cb=ct.sizeof(Counters))
        if read(int(handle), ct.byref(counters), counters.cb) and counters.peak:
            return counters.peak / (1024.0 ** 2)
    except (AttributeError, OSError):
        pass
    return None


def wait_usage(process):
    """Reap a child after draining its pipes; return CPU seconds and peak MiB."""
    if not hasattr(os, "wait4"):
        process.wait()
        return None, windows_peak_mb(process) if os.name == "nt" else None
    _, status, usage = os.wait4(process.pid, 0)
    process.returncode = os.waitstatus_to_exitcode(status)
    scale = 1024.0 ** 2 if sys.platform == "darwin" else 1024.0
    peak = usage.ru_maxrss / scale if usage.ru_maxrss > 0 else None
    return usage.ru_utime + usage.ru_stime, peak
