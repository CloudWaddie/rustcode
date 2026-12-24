"""Local notebook process. One instance per selected, trusted document.

Use an installed IPython kernel over Jupyter's protocol. Python installations
without the Jupyter packages use a persistent Python namespace. Commands and
events on the private pipes use single-line JSON in both modes.
"""
import ast
import builtins
import contextlib
import importlib.util
import io
import json
import os
import queue
import signal
import sys
import tempfile
import threading
import time
import traceback

# Isolate the transport from prints and writes to stdout in a plain Python cell.
control = os.fdopen(os.dup(0), "rb")
events = os.fdopen(os.dup(1), "wb", buffering=0)
with open(os.devnull, "r+b") as null:
    os.dup2(null.fileno(), 0)
    os.dup2(null.fileno(), 1)
jobs = queue.Queue()
closing = threading.Event()
interrupt = threading.Event()
executing = threading.Event()
kernel = None
budget = 0
truncated = False
OUTPUT_LIMIT = 8 * 1024 * 1024


def send(kind, **data):
    msg = json.dumps(dict(event=kind, **data), ensure_ascii=True, allow_nan=False)
    events.write((msg + "\n").encode("ascii"))


def output(payload, display_id=None, update=False):
    global budget, truncated
    if truncated:
        return
    size = len(json.dumps(payload, ensure_ascii=True))
    budget += size + 64
    if budget > OUTPUT_LIMIT:
        truncated = True
        payload = dict(output_type="stream", name="stderr",
                       text="\nOutput truncated at 8 MiB.\n")
    send("output", output=payload, display_id=display_id, update=update)


def control_loop():
    try:
        for line in control:
            req = json.loads(line)
            if req["op"] == "stop":
                break
            if req["op"] == "interrupt":
                interrupt.set()
                if executing.is_set() and kernel is None:
                    signal.raise_signal(signal.SIGINT) if os.name == "nt" else os.kill(os.getpid(), signal.SIGINT)
            elif req["op"] == "run":
                jobs.put(req)
    finally:
        closing.set()
        interrupt.set()
        jobs.put(None)
        if executing.is_set() and kernel is None and os.name != "nt":
            os.kill(os.getpid(), signal.SIGINT)


def jupyter_run(client, source):
    request = client.execute(source, store_history=True, allow_stdin=False, stop_on_error=False)
    sent_at = None
    failed = False
    last_check = time.monotonic()
    while True:
        if interrupt.is_set() and sent_at is None:
            kernel.interrupt_kernel()
            sent_at = time.monotonic()
        if closing.is_set() or (sent_at is not None and time.monotonic() - sent_at > 4):
            raise RuntimeError("Kernel did not respond to an interrupt.")
        if time.monotonic() - last_check > 1:
            if not kernel.is_alive():
                raise RuntimeError("The Jupyter kernel exited.")
            last_check = time.monotonic()
        try:
            msg = client.get_iopub_msg(timeout=0.12)
        except queue.Empty:
            continue
        if msg.get("parent_header", {}).get("msg_id") != request:
            continue
        kind = msg["msg_type"]
        data = msg["content"]
        if kind == "status" and data["execution_state"] == "idle":
            break
        if kind == "execute_input":
            send("count", count=data["execution_count"])
        elif kind == "clear_output":
            send("clear", wait=bool(data.get("wait")))
        elif kind in ("display_data", "execute_result", "update_display_data"):
            out = dict(output_type="execute_result" if kind == "execute_result" else "display_data",
                       data=data["data"], metadata=data.get("metadata", {}))
            if kind == "execute_result":
                out["execution_count"] = data["execution_count"]
            output(out, data.get("transient", {}).get("display_id"), kind == "update_display_data")
        elif kind == "stream":
            output(dict(output_type=kind, name=data["name"], text=data["text"]))
        elif kind == "error":
            failed = True
            output(dict(output_type=kind, ename=data["ename"], evalue=data["evalue"],
                        traceback=data.get("traceback", [])))
    # Drain the matching shell reply, including aborted requests with no output.
    end = time.monotonic() + 3
    while time.monotonic() < end:
        try:
            reply = client.get_shell_msg(timeout=0.2)
        except queue.Empty:
            continue
        if reply.get("parent_header", {}).get("msg_id") == request:
            return failed or reply["content"].get("status") != "ok"
    return failed


class Stream(io.TextIOBase):
    def __init__(self, name):
        self.name = name
        self.pending = []

    def write(self, s):
        if not isinstance(s, str):
            raise TypeError("Expected a string")
        if s and not truncated:
            self.pending.append(s[:OUTPUT_LIMIT + 1])
            if "\n" in s or len(s) > 8192 or len(self.pending) >= 128:
                self.flush()
        return len(s)

    @property
    def encoding(self):
        return "utf-8"

    def writable(self):
        return True

    def flush(self):
        if self.pending:
            text = "".join(self.pending)
            self.pending.clear()
            output(dict(output_type="stream", name=self.name, text=text))


def python_run(source, count, namespace):
    filename = "<cell %d>" % count
    send("count", count=count)
    stdout, stderr = Stream("stdout"), Stream("stderr")
    failed = False
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            body = ast.parse(source, filename, mode="exec")
            last = None
            if body.body and isinstance(body.body[-1], ast.Expr) and not source.rstrip().endswith(";"):
                last = ast.Expression(body.body.pop().value)
            exec(compile(body, filename, "exec"), namespace)
            if last is not None:
                value = eval(compile(last, filename, "eval"), namespace)
                if value is not None:
                    stdout.flush()
                    stderr.flush()
                    namespace["_"] = value
                    output(dict(output_type="execute_result", execution_count=count,
                                metadata={}, data={"text/plain": repr(value)}))
        except BaseException as error:
            failed = True
            stdout.flush()
            stderr.flush()
            frames = traceback.format_exception(type(error), error, error.__traceback__.tb_next)
            output(dict(output_type="error", ename=type(error).__name__,
                        evalue=str(error), traceback="".join(frames).splitlines()))
        finally:
            stdout.flush()
            stderr.flush()
    return failed


def main(directory):
    global kernel, budget, truncated
    client = None
    namespace = {"__name__": "__main__", "__builtins__": builtins}
    try:
        if importlib.util.find_spec("ipykernel") and importlib.util.find_spec("jupyter_client"):
            from jupyter_client import KernelManager
            kernel = KernelManager(kernel_name="python3", connection_file=os.path.join(directory, "kernel.json"))
            # Never substitute a command from the notebook's kernelspec field.
            kernel.kernel_spec.argv = [sys.executable, "-m", "ipykernel_launcher", "-f", "{connection_file}"]
            kernel.start_kernel(cwd=os.getcwd(), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            client = kernel.blocking_client()
            client.start_channels()
            client.wait_for_ready(timeout=18)
        else:
            sys.path.insert(0, os.getcwd())
        version = ".".join(map(str, sys.version_info[:3]))
        send("ready", name=f"Python {version}" + (" (ipykernel)" if client else " (Local)"))
        count = 0
        threading.Thread(target=control_loop, daemon=True).start()
        while not closing.is_set():
            job = jobs.get()
            if job is None:
                break
            count += 1
            budget, truncated = 0, False
            interrupt.clear()
            executing.set()
            try:
                failed = jupyter_run(client, job["source"]) if client else python_run(job["source"], count, namespace)
            finally:
                executing.clear()
            send("complete", failed=failed)
    finally:
        if client:
            client.stop_channels()
        if kernel and kernel.has_kernel:
            kernel.shutdown_kernel(now=True)


if __name__ == "__main__":
    import subprocess
    try:
        with tempfile.TemporaryDirectory(prefix="rust-code-notebook-") as directory:
            main(directory)
    except BaseException as error:
        if not closing.is_set():
            send("fatal", message=f"{type(error).__name__}: {error}")
