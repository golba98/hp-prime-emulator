"""inspect_session.py against the engine's protocol and a fake helper; no
firmware, no USB."""

import contextlib
import io
import json
import os
import queue
import re
import struct
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from scripts.emulator import inspect_session as inspection

ROOT = Path(__file__).resolve().parents[2]

READY_REPORT = {
    'version': 1,
    'resource_identity': None,
    'lifecycle': 'ready',
    'readiness': {
        'memory_gate_acquired': True,
        'owners_paused': True,
        'active_engines': 0,
        'parked_native_callbacks': 0,
        'live_restore_ready': True,
        'blockers': [],
    },
    'owners': [
        {'thread_id': 0, 'phase': 'boundary', 'service_id': None, 'service_name': None,
         'caller_pc': None, 'blocked_handle': None, 'entered_ms': None, 'completed_ms': None,
         'acknowledged_epoch': 3},
        {'thread_id': 7, 'phase': 'exited', 'service_id': None, 'service_name': None,
         'caller_pc': None, 'blocked_handle': None, 'entered_ms': None, 'completed_ms': None,
         'acknowledged_epoch': 0},
    ],
    'resources': {name: {'captured': True} for name in inspection.CAPTURED_COMPONENTS},
    'diagnostics': {},
}

# Speaks the session protocol on stdout; FAKE_HELPER_MODE and
# FAKE_HELPER_PROTOCOL choose how it behaves.
FAKE_HELPER = '''#!/usr/bin/env python3
import json, os, struct, sys
protocol = int(os.environ.get('FAKE_HELPER_PROTOCOL', '0'))
mode = os.environ.get('FAKE_HELPER_MODE', 'ok')
if sys.argv[1] == 'protocol':
    print(json.dumps({'protocol': protocol, 'inspection_schema': 1, 'build': {}}))
    sys.exit(0)
out = sys.stdout.buffer
def packet(kind, data):
    out.write(struct.pack('<IB', len(data), kind) + data)
    out.flush()
def event(value):
    packet(1, json.dumps(value).encode())
event({'event': 'hello', 'version': protocol})
packet(2, bytes(8))
print('booting', file=sys.stderr, flush=True)
if mode == 'crash':
    print('fatal: pretend fault at pc=0x00001234', file=sys.stderr, flush=True)
    sys.exit(3)
event({'event': 'lifecycle', 'state': 'ready'})
while True:
    header = sys.stdin.buffer.read(5)
    if len(header) < 5:
        break
    size, kind = struct.unpack('<IB', header)
    command = json.loads(sys.stdin.buffer.read(size))
    if command['command'] == 'shutdown':
        break
    if command['command'] == 'inspect':
        event({'event': 'inspection', 'request': command['request'], 'report': REPORT})
'''


def packet(kind, value):
    data = value if isinstance(value, bytes) else json.dumps(value).encode()
    return struct.pack('<IB', len(data), kind) + data


class ProtocolTests(unittest.TestCase):
    def test_versions_match_the_engine(self):
        for path, constant in [
            ('crates/ppl-engine/src/session.rs', inspection.PROTOCOL_VERSION),
            ('crates/ppl-engine/src/inspection.rs', inspection.INSPECTION_SCHEMA),
        ]:
            text = (ROOT / path).read_text()
            version = int(re.search(r'pub const VERSION: u32 = (\d+);', text).group(1))
            self.assertEqual(version, constant, f'{path} changed VERSION; update the script')

    def test_events_are_read_and_frames_drained(self):
        stream = io.BytesIO(packet(1, {'event': 'hello', 'version': 11})
                            + packet(2, bytes(16))
                            + packet(1, {'event': 'status', 'message': 'x'}))
        output = queue.Queue()
        inspection.events(stream, output)
        self.assertEqual(output.get_nowait(), {'event': 'hello', 'version': 11})
        self.assertEqual(output.get_nowait()['event'], 'status')
        self.assertIsInstance(output.get_nowait(), EOFError)

    def test_oversized_packets_are_refused(self):
        output = queue.Queue()
        inspection.events(io.BytesIO(struct.pack('<IB', inspection.MAX_PACKET + 1, 1)), output)
        self.assertIsInstance(output.get_nowait(), ValueError)

    def test_commands_are_type_3_packets(self):
        child = mock.Mock(stdin=io.BytesIO())
        inspection.send(child, {'command': 'inspect', 'request': 1})
        data = child.stdin.getvalue()
        size, kind = struct.unpack('<IB', data[:5])
        self.assertEqual(kind, 3)
        self.assertEqual(json.loads(data[5:5 + size]), {'command': 'inspect', 'request': 1})


class Recorded(dict):
    """A message that notes in `seen` which fields of each Rust type are read."""

    # Where a nested message has a Rust type of its own.
    NESTED = {('Inspection', 'report'): 'SessionInspection',
              ('SessionInspection', 'readiness'): 'SnapshotReadiness',
              ('SessionInspection', 'owners'): 'OwnerObservation'}

    def __init__(self, value, kind, seen):
        super().__init__((key, self.wrap(item, self.NESTED.get((kind, key)), seen))
                         for key, item in value.items())
        self.kind, self.seen = kind, seen

    @classmethod
    def wrap(cls, value, kind, seen):
        if kind is None:
            return value
        if isinstance(value, list):
            return [cls(item, kind, seen) for item in value]
        return cls(value, kind, seen)

    def __getitem__(self, key):
        self.seen.setdefault(self.kind, set()).add(key)
        return super().__getitem__(key)

    def get(self, key, default=None):
        self.seen.setdefault(self.kind, set()).add(key)
        return super().get(key, default)


def snake_case(name):
    return re.sub(r'(?<!^)(?=[A-Z])', '_', name).lower()


def rust_body(path, header):
    """The lines between `header {` and its closing brace, without comments."""
    text = re.sub(r'//.*', '', (ROOT / path).read_text())
    match = re.search(rf'^( *){re.escape(header)} \{{\n(.*?)^\1\}}', text, re.M | re.S)
    if match is None:
        raise AssertionError(f'`{header}` is no longer in {path}')
    return match.group(2)


def rust_struct(name):
    body = rust_body('crates/ppl-engine/src/inspection.rs', f'pub struct {name}')
    return set(re.findall(r'^    pub (\w+):', body, re.M))


def rust_variants(path, name):
    """Each variant of an enum, as serialized, with its fields."""
    body = rust_body(path, f'pub enum {name}')
    found = re.findall(r'^    (\w+)(?:,| \{\n(.*?)^    \},| \{ (.*?) \},)$', body, re.M | re.S)
    return {snake_case(variant): set(re.findall(r'(?:^ *|, )(\w+): ', lines or line, re.M))
            for variant, lines, line in found}


class MessageShapeTests(unittest.TestCase):
    """The fields the script reads and writes, against the Rust types. A
    renamed field fails here even when nobody raised the protocol version."""

    SESSION = 'crates/ppl-engine/src/session.rs'

    def read(self, *messages):
        """Feeds events to `query`; returns the fields read and the child."""
        seen = {}
        output = queue.Queue()
        for variant, message in messages:
            output.put(Recorded(message, variant, seen))
        child = mock.Mock(stdin=io.BytesIO())
        args = mock.Mock(boot_timeout=5, reply_timeout=5)
        try:
            inspection.query(child, output, args)
        except inspection.InspectionError:
            pass
        return seen, child

    HELLO = ('Hello', {'event': 'hello', 'version': inspection.PROTOCOL_VERSION})
    READY = ('Lifecycle', {'event': 'lifecycle', 'state': 'ready'})
    INSPECTION = ('Inspection', {'event': 'inspection', 'request': 1, 'report': READY_REPORT})

    def test_the_ready_report_has_exactly_the_engine_s_fields(self):
        self.assertEqual(set(READY_REPORT), rust_struct('SessionInspection'))
        self.assertEqual(set(READY_REPORT['readiness']), rust_struct('SnapshotReadiness'))
        for owner in READY_REPORT['owners']:
            self.assertEqual(set(owner), rust_struct('OwnerObservation'))

    def test_every_event_field_read_exists_in_the_engine(self):
        events = rust_variants(self.SESSION, 'Event')
        for final in [self.INSPECTION,
                      ('Error', {'event': 'error', 'message': 'x'}),
                      ('Closed', {'event': 'closed', 'message': 'x'})]:
            seen, _ = self.read(self.HELLO, self.READY, final)
            self.assertIn(final[0], seen)
            for kind, fields in seen.items():
                if snake_case(kind) in events:
                    known = events[snake_case(kind)] | {'event'}
                else:
                    known = rust_struct(kind)
                self.assertLessEqual(fields, known, f'{kind} fields the engine does not send')

    def test_the_inspection_reads_all_of_the_readiness_report(self):
        seen, _ = self.read(self.HELLO, self.READY, self.INSPECTION)
        self.assertEqual(seen['SnapshotReadiness'], rust_struct('SnapshotReadiness'))
        self.assertEqual(seen['OwnerObservation'], {'thread_id', 'phase', 'acknowledged_epoch'})

    def test_values_the_script_compares_exist_in_the_engine(self):
        self.assertIn('ready', rust_variants(self.SESSION, 'Lifecycle'))
        phases = rust_variants('crates/ppl-engine/src/inspection.rs', 'OwnerPhase')
        self.assertLessEqual({'boundary', 'exited'}, set(phases))
        checked = (ROOT / 'crates/ppl-engine/src/live.rs').read_text()
        checked = checked[checked.index('fn verify_inspection('):]
        checked = checked[:checked.index('\n}\n')]
        self.assertEqual(set(re.findall(r'"(\w+_component)"', checked)),
                         set(inspection.CAPTURED_COMPONENTS))

    def test_the_commands_sent_exist_in_the_engine(self):
        commands = rust_variants(self.SESSION, 'Command')
        _, child = self.read(self.HELLO, self.READY, self.INSPECTION)
        sent = json.loads(child.stdin.getvalue()[5:])
        self.assertEqual(set(sent) - {'command'}, commands[sent['command']])
        self.assertEqual(commands['shutdown'], set())


class ReadinessTests(unittest.TestCase):
    def test_a_coherent_claim_has_no_problems(self):
        self.assertEqual(inspection.readiness_problems(READY_REPORT), [])

    def test_an_incoherent_claim_names_every_reason(self):
        report = json.loads(json.dumps(READY_REPORT))
        report['readiness'].update(active_engines=2, blockers=['input pending'])
        report['owners'][0]['acknowledged_epoch'] = 0
        report['resources']['managed_component']['captured'] = False
        problems = inspection.readiness_problems(report)
        self.assertIn('2 engine(s) still active', problems)
        self.assertIn('blockers listed: input pending', problems)
        self.assertIn('owners neither exited nor acknowledged at a boundary: 0', problems)
        self.assertIn('not captured: managed_component', problems)

    def test_a_report_that_claims_nothing_is_not_judged(self):
        report = json.loads(json.dumps(READY_REPORT))
        report['readiness'].update(live_restore_ready=False, owners_paused=False,
                                   blockers=['owners running'])
        self.assertEqual(inspection.readiness_problems(report), [])


@unittest.skipIf(os.name == 'nt', 'the fake helper is a shebang script')
class FakeHelperTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        root = Path(self.directory.name)
        self.helper = root / 'fake-helper'
        self.helper.write_text(
            FAKE_HELPER.replace("'report': REPORT", "'report': " + repr(READY_REPORT)))
        self.helper.chmod(0o755)
        self.initial = root / 'initial'
        for drive in ['A', 'C']:
            (self.initial / drive).mkdir(parents=True)
            (self.initial / drive / 'file').write_text(drive)
        self.stderr = root / 'helper-stderr.txt'

    def tearDown(self):
        self.directory.cleanup()

    def run_main(self, mode, protocol=inspection.PROTOCOL_VERSION):
        argv = ['--helper', str(self.helper), '--firmware', str(self.helper),
                '--initial-data', str(self.initial), '--boot-timeout', '20',
                '--reply-timeout', '20', '--stderr-out', str(self.stderr)]
        out = io.StringIO()
        environment = {'FAKE_HELPER_MODE': mode, 'FAKE_HELPER_PROTOCOL': str(protocol)}
        with mock.patch.dict(os.environ, environment), contextlib.redirect_stdout(out):
            code = inspection.main(argv)
        return code, json.loads(out.getvalue())

    def test_a_ready_session_is_inspected_and_its_readiness_checked(self):
        code, result = self.run_main('ok')
        self.assertEqual(code, 0, result)
        self.assertTrue(result['inspection_collected'])
        self.assertTrue(result['session_ready'])
        self.assertEqual(result['readiness_check']['problems'], [])
        self.assertTrue(result['readiness_check']['coherent'])
        self.assertEqual(result['helper']['identity']['protocol'], inspection.PROTOCOL_VERSION)
        self.assertEqual(result['helper']['exit_status'], 0)
        # The original storage is untouched; the helper used a copy.
        self.assertEqual((self.initial / 'A' / 'file').read_text(), 'A')

    def test_a_helper_that_dies_reports_the_end_of_its_stderr(self):
        code, result = self.run_main('crash')
        self.assertEqual(code, 1)
        self.assertFalse(result['inspection_collected'])
        self.assertIn('fatal: pretend fault at pc=0x00001234', result['helper_stderr_tail'])
        self.assertIn('fatal: pretend fault', self.stderr.read_text())

    def test_a_helper_of_another_protocol_is_refused_before_it_boots(self):
        code, result = self.run_main('ok', protocol=7)
        self.assertEqual(code, 1)
        self.assertIn('session protocol 7', result['error'])
        self.assertIn('cargo build -p prime-emulator', result['error'])


if __name__ == '__main__':
    unittest.main()
