#!/usr/bin/env python3
"""Inspect a disposable firmware session, including boot failures. Never opens USB.

The helper boots from a temporary copy of the initialized storage, so the
profile it was copied from never changes. The report is printed as JSON; on
failure it carries the last lines of the helper's stderr.
"""
import argparse
import json
from pathlib import Path
import queue
import shutil
import struct
import subprocess
import tempfile
import threading
import time

# These must equal VERSION in crates/ppl-engine/src/session.rs and
# crates/ppl-engine/src/inspection.rs; scripts/tests/test_inspect_session.py
# fails when they drift apart.
PROTOCOL_VERSION = 11
INSPECTION_SCHEMA = 1
CAPTURED_COMPONENTS = ('kernel_component', 'managed_component', 'producer_component')
MAX_PACKET = 4 * 1024 * 1024
STDERR_TAIL_LINES = 40


class InspectionError(Exception):
    """A failed inspection, with the end of the helper's stderr."""

    def __init__(self, message, stderr_tail=()):
        super().__init__(message)
        self.stderr_tail = list(stderr_tail)


def exact(stream, count):
    result = bytearray()
    while len(result) < count:
        block = stream.read(count - len(result))
        if not block:
            raise EOFError('helper closed its output')
        result.extend(block)
    return result


def events(stream, output):
    """Puts each JSON event (packet type 1) on `output`; frames (type 2)
    are drained. Ends with the exception that stopped reading."""
    try:
        while True:
            size, kind = struct.unpack('<IB', exact(stream, 5))
            if size > MAX_PACKET:
                raise ValueError('oversized helper packet')
            data = exact(stream, size)
            if kind == 1:
                output.put(json.loads(data))
    except (EOFError, OSError, ValueError) as error:
        output.put(error)


def send(child, command):
    """Writes one command packet (type 3)."""
    payload = json.dumps(command).encode()
    child.stdin.write(struct.pack('<IB', len(payload), 3) + payload)
    child.stdin.flush()


def helper_identity(helper, timeout=10):
    """What `<helper> protocol` reports, or None for a helper built before
    that command existed (the handshake still checks its version)."""
    try:
        done = subprocess.run([str(helper), 'protocol'], capture_output=True,
                              timeout=timeout, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return None
    if done.returncode != 0:
        return None
    try:
        return json.loads(done.stdout)
    except ValueError:
        return None


def readiness_problems(report):
    """Why a report contradicts its own live-restore readiness, following
    the parent's check (`verify_inspection` in crates/ppl-engine/src/live.rs)
    except for the resource identity, which only the parent can compute.
    Empty when the report is coherent; a report that is not ready names its
    reasons in `readiness.blockers` instead."""
    readiness = report['readiness']
    owners = report.get('owners') or []
    problems = []
    if len(owners) > 128:
        problems.append(f'{len(owners)} owners (at most 128)')
    if len(readiness.get('blockers') or []) > 32:
        problems.append('more than 32 blockers')
    if not readiness['live_restore_ready']:
        return problems
    if not readiness['memory_gate_acquired']:
        problems.append('the memory gate is not acquired')
    if not readiness['owners_paused']:
        problems.append('the owners are not paused')
    if readiness['active_engines'] != 0:
        problems.append(f"{readiness['active_engines']} engine(s) still active")
    if readiness['parked_native_callbacks'] != 0:
        problems.append(f"{readiness['parked_native_callbacks']} native callback(s) parked")
    if readiness['blockers']:
        problems.append('blockers listed: ' + '; '.join(readiness['blockers']))
    if not any(o['thread_id'] == 0 and o['phase'] == 'boundary' for o in owners):
        problems.append('thread 0 is not at a boundary')
    unsettled = [o['thread_id'] for o in owners
                 if o['phase'] != 'exited'
                 and (o['phase'] != 'boundary' or o['acknowledged_epoch'] == 0)]
    if unsettled:
        problems.append('owners neither exited nor acknowledged at a boundary: '
                        + ', '.join(str(t) for t in unsettled))
    resources = report.get('resources') or {}
    missing = [c for c in CAPTURED_COMPONENTS
               if not isinstance(resources.get(c), dict) or resources[c].get('captured') is not True]
    if missing:
        problems.append('not captured: ' + ', '.join(missing))
    return problems


def stderr_tail(path, lines=STDERR_TAIL_LINES):
    try:
        return path.read_text(errors='replace').splitlines()[-lines:]
    except OSError:
        return []


def query(child, output, args):
    """Waits for the handshake and readiness, then asks for one inspection."""
    ready, hello = False, False
    deadline = time.monotonic() + args.boot_timeout
    while time.monotonic() < deadline:
        try:
            event = output.get(timeout=max(0.001, deadline - time.monotonic()))
        except queue.Empty:
            break
        if isinstance(event, Exception):
            raise InspectionError(f'helper stopped before it was ready: {event}')
        if event.get('event') == 'hello':
            if event.get('version') != PROTOCOL_VERSION:
                raise InspectionError(
                    f"the helper speaks session protocol {event.get('version')}, "
                    f'this script {PROTOCOL_VERSION}: rebuild the helper '
                    '(cargo build -p prime-emulator) or update this script')
            hello = True
        if event.get('event') == 'lifecycle' and event.get('state') == 'ready':
            ready = True
            break
    if not hello:
        raise InspectionError('no verified protocol handshake')
    send(child, {'command': 'inspect', 'request': 1})
    deadline = time.monotonic() + args.reply_timeout
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise InspectionError('inspection reply deadline expired')
        try:
            event = output.get(timeout=remaining)
        except queue.Empty:
            raise InspectionError('inspection reply deadline expired') from None
        if isinstance(event, Exception):
            raise InspectionError(f'helper stopped before it replied: {event}')
        if event.get('event') in ['error', 'closed']:
            raise InspectionError(f"helper {event['event']}: {event.get('message')}")
        if event.get('event') == 'inspection':
            if event.get('request') != 1 or event['report']['version'] != INSPECTION_SCHEMA:
                raise InspectionError('inspection identity/version mismatch')
            report = event['report']
            readiness = report['readiness']
            problems = readiness_problems(report)
            return {
                'inspection_collected': True,
                'ready_observed_before_query': ready,
                'session_ready': report['lifecycle'] == 'ready',
                'readiness_check': {
                    'live_restore_ready': readiness['live_restore_ready'],
                    'coherent': not problems,
                    'problems': problems,
                    'blockers': readiness.get('blockers') or [],
                },
                'report': report,
            }


def inspect(args):
    if args.boot_timeout <= 0 or args.reply_timeout <= 0:
        raise ValueError('timeouts must be positive')
    initial = args.initial_data.resolve()
    if initial.is_symlink() or any(p.is_symlink() for p in initial.rglob('*')):
        raise ValueError('initialized test storage must not contain symlinks')
    identity = helper_identity(args.helper.resolve())
    if identity is not None and identity.get('protocol') != PROTOCOL_VERSION:
        raise InspectionError(
            f"the helper speaks session protocol {identity.get('protocol')}, this script "
            f'{PROTOCOL_VERSION}: rebuild the helper (cargo build -p prime-emulator) or '
            'update this script')
    with tempfile.TemporaryDirectory(prefix='prime-inspection-') as directory:
        profile = Path(directory) / 'profile'
        for drive in ['A', 'C']:
            shutil.copytree(initial / drive, profile / drive)
        command = [str(args.helper.resolve()), 'session', '--firmware',
                   str(args.firmware.resolve()), '--data-dir', str(profile)]
        if args.os_rom:
            command += ['--os-rom', str(args.os_rom.resolve())]
        errors_path = Path(directory) / 'stderr'
        try:
            with errors_path.open('w') as errors:
                child = subprocess.Popen(command, stdin=subprocess.PIPE,
                                         stdout=subprocess.PIPE, stderr=errors)
                output = queue.Queue(maxsize=64)
                reader = threading.Thread(target=events, args=(child.stdout, output),
                                          daemon=True)
                reader.start()
                try:
                    result = query(child, output, args)
                finally:
                    try:
                        send(child, {'command': 'shutdown'})
                        child.wait(timeout=5)
                    except (OSError, subprocess.TimeoutExpired):
                        child.kill()
                        child.wait()
                    # A bounded queue may leave the daemon reader awaiting a
                    # consumer; its process lifetime ends with this tool. Its
                    # pipe is closed only once it stopped reading.
                    reader.join(timeout=1)
                    pipes = [child.stdin] + ([] if reader.is_alive() else [child.stdout])
                    for pipe in pipes:
                        try:
                            pipe.close()
                        except OSError:
                            pass
            result['helper'] = {'identity': identity, 'exit_status': child.returncode}
            return result
        except (OSError, ValueError, EOFError) as error:
            raise InspectionError(str(error), stderr_tail(errors_path)) from error
        except InspectionError as error:
            error.stderr_tail = stderr_tail(errors_path)
            raise
        finally:
            if args.stderr_out:
                try:
                    shutil.copyfile(errors_path, args.stderr_out)
                except OSError:
                    pass


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['helper', 'firmware', 'initial-data']:
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--os-rom', type=Path)
    parser.add_argument('--boot-timeout', type=float, default=30)
    parser.add_argument('--reply-timeout', type=float, default=5)
    parser.add_argument('--stderr-out', type=Path,
                        help="also save the helper's whole stderr here")
    args = parser.parse_args(argv)
    try:
        print(json.dumps(inspect(args), indent=2))
        return 0
    except InspectionError as error:
        print(json.dumps({'inspection_collected': False, 'error': str(error),
                          'helper_stderr_tail': error.stderr_tail}, indent=2))
        return 1
    except (OSError, ValueError) as error:
        print(json.dumps({'inspection_collected': False, 'error': str(error)}, indent=2))
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
