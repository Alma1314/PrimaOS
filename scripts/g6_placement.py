"""Bind only the paused benchmark guest's vCPU threads before its first instruction."""
import json
import os
from pathlib import Path
import signal
import socket
import struct
import sys
import time

CORES = [2, 4, 6, 0]


def placement(rows):
    threads = {item["cpu-index"]: item["thread-id"] for item in rows}
    if (len(rows) not in (1, 2, 4) or set(threads) != set(range(len(rows)))
            or len(set(threads.values())) != len(rows)):
        raise ValueError("invalid QMP CPU topology")
    return [(threads[i], CORES[i]) for i in range(len(rows))]


def request(stream, command):
    stream.write(json.dumps({"execute": command}).encode() + b"\n")
    while True:
        response = json.loads(stream.readline())
        if "event" not in response:
            return response["return"]


def start(pid, path):
    with socket.socket(socket.AF_UNIX) as sock:
        while True:
            try:
                sock.connect(path)
                break
            except (FileNotFoundError, ConnectionRefusedError):
                time.sleep(0.01)
        peer, uid, _ = struct.unpack("3i", sock.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        if peer != pid or uid != os.getuid():
            raise ValueError("QMP peer differs from spawned guest")
        with sock.makefile("rwb", buffering=0) as stream:
            if "QMP" not in json.loads(stream.readline()):
                raise ValueError("missing greeting")
            request(stream, "qmp_capabilities")
            if request(stream, "query-status")["status"] != "prelaunch":
                raise ValueError("guest already running")
            pairs = placement(request(stream, "query-cpus-fast"))
            for tid, cpu in pairs:
                if not (Path(f"/proc/{pid}/task/{tid}").is_dir() and os.sched_getaffinity(tid) == set(CORES)):
                    raise ValueError("guest thread or inherited mask mismatch")
                os.sched_setaffinity(tid, {cpu})
                if os.sched_getaffinity(tid) != {cpu}:
                    raise ValueError("vCPU placement failed")
            request(stream, "cont")
            print("PRIMA_G6_PLACEMENT", pid, json.dumps([cpu for _, cpu in pairs]))


if __name__ == "__main__":
    signal.alarm(5)
    start(int(sys.argv[1]), sys.argv[2])
