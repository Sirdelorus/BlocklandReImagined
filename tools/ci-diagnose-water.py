#!/usr/bin/env python3
"""Issue #470 diagnostic: what happens on a Windows runner to the slow water
test, and can the rest of bri-client/lib fit the gate's per-binary cap?

Round 1 (done): the shard-0 failures show `bri-client/lib` starting
`app::render::repeated_water_tests::repeated_native_water_obeys...`, an
unnamed thread overflowing its stack, and then nothing -- the process stays
alive until the gate's kill. Running the water test alone under
control/default/8-MiB-stack variants reproduced the hang twice, identically:
the overflow lands ~17 s in, during the heavy DXC compiles of #463's shaders
(12-25 s each on WARP), the exception is swallowed (no WER, no debugger),
and the frame loop dies silently. RUST_MIN_STACK does not help, so the
overflowing thread is a native one, not a std-spawned Rust thread.

Round 2 (this revision) asks the two questions that decide the fix:
  fxcwater          the water test on FXC instead of DXC (a different
                    compiler, same WARP): is DXC's native thread the one
                    overflowing?
  lib-without-water every other shard-0 test, minus the water test, with
                    the gate's own --skip list: does the rest of the
                    library fit 60 minutes on WARP, and which tests are
                    slowest?

While each run goes, it probes the process (alive, CPU, thread count,
working set) and looks for Windows Error Reporting / JIT-debugger helper
processes. Everything the instrumented build prints carries a DIAG marker
and an elapsed-seconds stamp.

Diagnostic only; remove with the rest of the #470 investigation.
"""

import json
import os
import re
import subprocess
import sys
import threading
import time
import tomllib

WATER_TEST = (
    "app::render::repeated_water_tests::"
    "repeated_native_water_obeys_flat_scenery_overrides_and_nonflat_maps_keep_it"
)
CONTROL_TEST = (
    "app::lighting::tests::"
    "returning_to_legacy_reapplies_retained_cleanup_without_rebaking"
)


def say(message):
    print(message, flush=True)


def powershell(script):
    """Run a PowerShell fragment, returning its stdout ("" on failure)."""
    try:
        result = subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=60,
        )
        return result.stdout.strip()
    except (OSError, subprocess.TimeoutExpired) as error:
        return f"<probe failed: {error}>"


def registry_state():
    """Is a JIT debugger or a crash-dump collector registered? Both can keep
    a crashed process from ending: AeDebug suspends it, LocalDumps writes a
    dump first. An empty answer means the default (the process ends)."""
    say("--- registry: crash handling ---")
    for key in (
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\AeDebug",
        r"HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting",
        r"HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps",
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows NT\CurrentVersion\AeDebug",
    ):
        query = subprocess.run(
            ["reg", "query", key], capture_output=True, text=True, errors="replace"
        )
        body = query.stdout.strip() if query.returncode == 0 else "<absent>"
        say(f"{key}:")
        for line in body.splitlines():
            say(f"  {line.strip()}")


def pe_stack_reserve(path):
    """The executable's reserved stack for its main thread, in bytes."""
    try:
        with open(path, "rb") as handle:
            data = handle.read(8192)
        if data[:2] != b"MZ":
            return None
        offset = int.from_bytes(data[0x3C : 0x40], "little")
        if data[offset : offset + 4] != b"PE\x00\x00":
            return None
        optional = offset + 24
        if int.from_bytes(data[optional : optional + 2], "little") != 0x20B:
            return None  # not PE32+
        return int.from_bytes(data[optional + 0x48 : optional + 0x4C], "little")
    except OSError:
        return None


def build():
    """Build bri-client's lib test binary; return its path."""
    say("--- building bri-client lib tests ---")
    started = time.time()
    process = subprocess.run(
        ["cargo", "test", "--locked", "-p", "bri-client", "--lib", "--no-run",
         "--message-format=json"],
        capture_output=True,
        text=True,
        errors="replace",
    )
    if process.returncode != 0:
        say(process.stderr[-4000:])
        raise SystemExit("the diagnostic build failed")
    executable = None
    for line in process.stdout.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") != "compiler-artifact":
            continue
        # The lib target is named bri_client (underscores); --lib builds only it.
        target = message.get("target") or {}
        if target.get("name") == "bri_client" and message.get("executable"):
            executable = message["executable"]
    if not executable or not os.path.exists(executable):
        raise SystemExit(f"no bri-client lib test binary in the build output")
    say(f"built in {time.time() - started:.0f}s: {executable}")
    reserve = pe_stack_reserve(executable)
    say(f"PE stack reserve (main thread): {reserve} bytes"
        if reserve else "PE stack reserve: unknown")
    return executable


def process_probe(pid):
    """One PowerShell snapshot: alive, CPU seconds, thread count, memory."""
    script = (
        f"$p = Get-Process -Id {pid} -ErrorAction SilentlyContinue; "
        "if ($p) { "
        "'alive cpu={0:n1}s threads={1} ws={2:n0}MB' -f "
        "[math]::Round($p.CPU,1), @($p.Threads).Count, "
        "[math]::Round($p.WorkingSet64/1MB) "
        "} else { 'gone' }"
    )
    return powershell(script)


def watcher_probe():
    """WER / crash-dialog / JIT-debugger helpers alive right now."""
    script = (
        "Get-Process -Name werfault,dw20,vsdebug,drwtsn32,chtsz -ErrorAction "
        "SilentlyContinue | Select-Object -ExpandProperty Name"
    )
    return powershell(script)


def child_dump(pid):
    """What this test binary spawned, if anything (a pipe-holding child)."""
    script = (
        f"Get-CimInstance Win32_Process -Filter 'ParentProcessId = {pid}' | "
        "Select-Object ProcessId,Name,CommandLine | Format-List"
    )
    children = powershell(script)
    say(f"children of {pid}: {children or '<none>'}")


def run_variant(name, executable, test, extra_env, timeout_s):
    say(f"=== {name}: {test} ({timeout_s}s cap) ===")
    env = dict(os.environ)
    env.update({
        "WGPU_BACKEND": "dx12",
        "WGPU_DX12_COMPILER": "dxc",
        "RUST_TEST_THREADS": "1",
        "RUST_BACKTRACE": "1",
        "CARGO_TERM_COLOR": "never",
    })
    env.update(extra_env)
    if extra_env:
        say(f"extra env: {extra_env}")
    started = time.time()
    process = subprocess.Popen(
        [executable, "--exact", test, "--nocapture", "--test-threads=1"],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
        env=env,
        bufsize=1,
    )

    def pump():
        for line in process.stdout:
            say(f"[{time.time() - started:7.1f}s] {line.rstrip()}")

    reader = threading.Thread(target=pump, daemon=True)
    reader.start()

    verdict = None
    while True:
        code = process.poll()
        elapsed = time.time() - started
        if code is not None:
            verdict = f"exited with code {code}"
            break
        if elapsed >= timeout_s:
            verdict = f"TIMEOUT after {timeout_s}s"
            break
        time.sleep(15)
        say(f"[{time.time() - started:7.1f}s] probe: {process_probe(process.pid)}"
            f" | watchers: {watcher_probe() or '<none>'}")

    if verdict and verdict.startswith("TIMEOUT"):
        say(f"final probe: {process_probe(process.pid)}")
        say(f"final watchers: {watcher_probe() or '<none>'}")
        child_dump(process.pid)
        kill = subprocess.run(
            ["taskkill", "/T", "/F", "/PID", str(process.pid)],
            capture_output=True, text=True, errors="replace",
        )
        say(f"taskkill: rc={kill.returncode} {kill.stdout.strip()} {kill.stderr.strip()}")

    try:
        process.wait(timeout=30)
    except subprocess.TimeoutExpired:
        say("the process outlived taskkill; giving up on it")
    reader.join(timeout=10)
    say(f"=== {name}: {verdict} (rc={process.returncode}) "
        f"after {time.time() - started:.0f}s ===")
    return verdict


RESULT_LINE = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored)\s*$")


def run_lib_without_water(executable, timeout_s):
    """Round 2, question 2: can the rest of bri-client/lib fit the gate's
    60-minute per-binary cap without the water test?

    Runs the binary the way CI shard 0 does -- the same environment, the
    same --skip list from gate-known-failures.toml, sequential threads --
    with only the water test skipped. Piped libtest prints one line per
    test when it COMPLETES, so with --test-threads=1 the gaps between
    completion stamps are the per-test durations, and a heartbeat every
    minute shows progress (and how long the current test has been
    running) while the library grinds through WARP.
    """
    toml_path = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                             "gate-known-failures.toml")
    with open(toml_path, "rb") as handle:
        data = tomllib.load(handle)
    skip_args = []
    for entry in data.get("skip", []) + data.get("nightly", []):
        skip_args += ["--skip", entry["test"]]
    skip_args += ["--skip", WATER_TEST]
    say(f"=== lib-without-water: every shard-0 test but the water test "
        f"({timeout_s}s cap, {len(skip_args) // 2} skips) ===")

    env = dict(os.environ)
    env.update({
        "WGPU_BACKEND": "dx12",
        "WGPU_DX12_COMPILER": "dxc",
        "RUST_TEST_THREADS": "1",
        "RUST_BACKTRACE": "1",
        "CARGO_TERM_COLOR": "never",
    })

    started = time.time()
    process = subprocess.Popen(
        [executable, "--test-threads=1", *skip_args],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
        env=env,
        bufsize=1,
    )

    counts = {"ok": 0, "FAILED": 0, "ignored": 0}
    timings = []  # (duration seconds, test name), in run order
    state = {"last": "<startup>", "last_at": started}
    stray = []  # non-libtest lines (failure reports), capped for the log

    def pump():
        for line in process.stdout:
            text = line.rstrip()
            match = RESULT_LINE.match(text)
            if not match:
                stray.append(text)
                if len(stray) > 200:
                    del stray[:-200]
                continue
            now = time.time()
            name, outcome = match.group(1), match.group(2)
            timings.append((now - state["last_at"], name))
            state["last"], state["last_at"] = name, now
            counts[outcome] += 1

    reader = threading.Thread(target=pump, daemon=True)
    reader.start()

    verdict = None
    while True:
        code = process.poll()
        elapsed = time.time() - started
        if code is not None:
            verdict = f"exited with code {code}"
            break
        if elapsed >= timeout_s:
            verdict = f"TIMEOUT after {timeout_s}s"
            break
        time.sleep(60)
        done = sum(counts.values())
        say(f"[{time.time() - started:7.1f}s] progress: {done} tests done "
            f"({counts['ok']} ok, {counts['FAILED']} failed, "
            f"{counts['ignored']} ignored); last finished {state['last']} "
            f"{time.time() - state['last_at']:.0f}s ago | "
            f"probe: {process_probe(process.pid)}")

    if verdict and verdict.startswith("TIMEOUT"):
        say(f"final probe: {process_probe(process.pid)}")
        child_dump(process.pid)
        kill = subprocess.run(
            ["taskkill", "/T", "/F", "/PID", str(process.pid)],
            capture_output=True, text=True, errors="replace",
        )
        say(f"taskkill: rc={kill.returncode} {kill.stdout.strip()} {kill.stderr.strip()}")

    try:
        process.wait(timeout=30)
    except subprocess.TimeoutExpired:
        say("the process outlived taskkill; giving up on it")
    reader.join(timeout=10)

    total = sum(seconds for seconds, _ in timings)
    say(f"=== lib-without-water: {verdict} (rc={process.returncode}) "
        f"after {time.time() - started:.0f}s ===")
    say(f"tests: {counts['ok']} ok, {counts['FAILED']} failed, "
        f"{counts['ignored']} ignored; {len(timings)} timed, "
        f"{total:.0f}s of test time")
    say("slowest tests:")
    for seconds, name in sorted(timings, reverse=True)[:10]:
        say(f"  {seconds:7.1f}s  {name}")
    if counts["FAILED"]:
        say("last output lines (failure reports):")
        for text in stray[-60:]:
            say(f"  {text}")
    return verdict


def main():
    if os.name != "nt":
        say("this diagnostic only means something on Windows; doing nothing")
        return 0
    say(f"python {sys.version.split()[0]} on {sys.platform}, "
        f"{os.cpu_count()} logical processors")
    registry_state()
    executable = build()
    run_variant("control", executable, CONTROL_TEST, {}, 300)
    # Round 2 of #470: the first round (default + 8-MiB stack) reproduced the
    # hang twice, identically: an unnamed NATIVE thread overflows ~17 s in,
    # during the heavy DXC compiles (#463's shaders take 12-25 s each on
    # WARP), the exception is swallowed, and the frame loop dies. Two
    # questions left: is DXC the overflowing compiler (run the water test on
    # FXC instead -- a different, older compiler, same WARP), and can the
    # rest of bri-client/lib fit the gate's 60-minute cap without the water
    # test? The cap is the gate's own 3600 s: finishing under it is the
    # answer "yes, it fits"; hitting it is the answer "no" (with progress
    # data showing how far it got). Round 2 changes no Rust code, so the
    # build is fully cached and the job fits its 180-minute limit with room.
    run_variant("fxcwater", executable, WATER_TEST,
                {"WGPU_DX12_COMPILER": "fxc"}, 10 * 60)
    run_lib_without_water(executable, 60 * 60)
    say("=== diagnostic complete ===")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
