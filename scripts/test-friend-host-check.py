#!/usr/bin/env python3
"""Offline fixtures for the borrowed-host gate and non-mutating preview."""
import pathlib
import subprocess
import tempfile
import unittest

SCRIPTS = pathlib.Path(__file__).resolve().parent


def diagnostics(root, siblings=False, sibling_online=False):
    (root / 'lscpu.txt').write_text(
        'Architecture: x86_64\nCPU(s): 8\nThread(s) per core: '
        + ('2' if siblings else '1') + '\nCore(s) per socket: 4\nSocket(s): 1\n')
    rows = ['# CPU,Core,Socket,Online']
    for cpu in range(4):
        rows.append(f'{cpu},{cpu},0,Y')
    if siblings:
        for cpu in range(4, 8):
            rows.append(f'{cpu},{cpu-4},0,{"Y" if sibling_online else "N"}')
    (root / 'lscpu-p.txt').write_text('\n'.join(rows) + '\n')
    (root / 'uname.txt').write_text('Linux friend 6.8.0-40-generic #40 SMP x86_64 GNU/Linux\n')
    (root / 'io-uring.txt').write_text('0\n')
    (root / 'meminfo.txt').write_text('MemTotal:       16777216 kB\n')
    (root / 'df.txt').write_text('Filesystem 1024-blocks Used Available Capacity Mounted on\n'
                                 '/dev/sda1  67108864 20000000 47108864 30% /\n')


class FriendHostCheck(unittest.TestCase):
    def run_check(self, root):
        return subprocess.run(['bash', str(SCRIPTS / 'friend-host-check.sh'), str(root)],
                              capture_output=True, text=True)

    def test_qualified_no_smt(self):
        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            diagnostics(root)
            result = self.run_check(root)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn('Verdict: QUALIFIED', result.stdout)

    def test_online_smt_sibling_fails_and_offline_passes(self):
        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            diagnostics(root, siblings=True, sibling_online=True)
            failed = self.run_check(root)
            self.assertEqual(failed.returncode, 2)
            self.assertIn('Online SMT siblings of candidate pins: 4,5,6,7', failed.stdout)
            diagnostics(root, siblings=True, sibling_online=False)
            self.assertEqual(self.run_check(root).returncode, 0)

    def test_missing_and_malformed_fail_closed(self):
        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            diagnostics(root)
            (root / 'io-uring.txt').unlink()
            self.assertIn('missing diagnostics', self.run_check(root).stderr)
            (root / 'io-uring.txt').write_text('unknown\n')
            (root / 'meminfo.txt').write_text('MemTotal: unknown\n')
            result = self.run_check(root)
            self.assertEqual(result.returncode, 2)
            self.assertIn('FAIL io_uring sysctl', result.stdout)
            self.assertIn('FAIL physical RAM', result.stdout)

    def test_dry_run_is_non_mutating(self):
        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            result = subprocess.run(['bash', str(SCRIPTS / 't9-run-local-linux.sh'),
                                     '--dry-run', 'pilot'], cwd=root,
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn('STATIC DRY RUN', result.stdout)
            self.assertIn('scripts/bench-host-preflight.sh', result.stdout)
            self.assertEqual(list(root.iterdir()), [])


if __name__ == '__main__':
    unittest.main()
