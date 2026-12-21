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
        {'thread_id': 0, 'phase': 'boundary', 'acknowledged_epoch': 3},
        {'thread_id': 7, 'phase': 'exited', 'acknowledged_epoch': 0},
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
