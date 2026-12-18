"""Linux process pause and CPU contention for reproducibility experiments."""
import hashlib
import os
import select
import signal
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path


def measure_process(argv, env=None, *, pause=None):
    start = time.perf_counter_ns()
    with tempfile.TemporaryFile(mode="w+") as out:
        stderr = subprocess.PIPE if pause else None
        with subprocess.Popen(argv, stdout=out, stderr=stderr, env=env) as child:
            try:
                pause_ns = pause_process(child, *pause) if pause else None
                if pause:
                    sys.stderr.buffer.write(child.stderr.read())
                _, status, usage = os.wait4(child.pid, 0)
                child.returncode = os.waitstatus_to_exitcode(status)
            except BaseException:
                child.kill()
                raise
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, argv)
        elapsed = time.perf_counter_ns() - start
        out.seek(0)
        text = out.read()
    cost = {"wall_ns": elapsed, "peak_rss_kib": usage.ru_maxrss}
    if pause_ns is not None:
        cost["observed_pause_ns"] = pause_ns
    return cost, text


def pause_process(child, marker, seconds):
    deadline = time.monotonic() + 30
    pending = b""
    while True:
        ready, _, _ = select.select([child.stderr], [], [], max(0, deadline - time.monotonic()))
        chunk = os.read(child.stderr.fileno(), 4096) if ready else b""
        if not chunk:
            raise RuntimeError(f"experiment did not reach {marker.strip().decode()} before pause")
        sys.stderr.buffer.write(chunk)
        pending += chunk
        if b"\n" + marker in b"\n" + pending:
            break
        pending = pending[-len(marker):]
    child.send_signal(signal.SIGSTOP)
    # A stop request alone does not prove that the experiment stopped.
    while True:
        pid, status = os.waitpid(child.pid, os.WNOHANG | os.WUNTRACED)
        if pid:
            if os.WIFSTOPPED(status):
                break
            child.returncode = os.waitstatus_to_exitcode(status)
            raise RuntimeError("experiment exited before the pause")
        if time.monotonic() >= deadline:
            raise RuntimeError("experiment did not stop")
        time.sleep(0.001)
    start = time.perf_counter_ns()
    time.sleep(seconds)
    duration = time.perf_counter_ns() - start
    child.send_signal(signal.SIGCONT)
    return duration


@contextmanager
def competing_cpu_load():
    original = os.sched_getaffinity(0)
    cpus = sorted(original)[:2]
    burners = []
    try:
        for cpu in cpus:
            burner = subprocess.Popen(
                [sys.executable, "-u", "-c",
                 "import os, sys\nos.sched_setaffinity(0, {int(sys.argv[1])})"
                 "\nprint('ready')\nwhile True: pass", str(cpu)],
                stdout=subprocess.PIPE,
            )
            burners.append(burner)
            with burner.stdout:
                if not select.select([burner.stdout], [], [], 5)[0] or burner.stdout.readline() != b"ready\n":
                    raise RuntimeError(f"CPU load process did not start on CPU {cpu}")
        os.sched_setaffinity(0, cpus)
        yield cpus, burners
    finally:
        os.sched_setaffinity(0, original)
        for burner in burners:
            burner.terminate()
            burner.wait()


def cpu_ticks(process):
    # The command name may contain spaces or parentheses. utime and stime are fields 14 and 15.
    fields = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def file_sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()
