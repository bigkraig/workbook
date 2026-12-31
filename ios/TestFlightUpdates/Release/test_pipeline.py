"""Exercise this checkout's real release script offline in a disposable home."""
import os
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

IOS = Path(__file__).resolve().parents[2]
BUNDLES = {
    'Carnet': 'com.birdstreetexotics.carnet',
    'Workbook': 'com.birdstreetexotics.workbook.app',
    'WarblerHaus': 'haus.warbler.warblerhaus',
    'Spotter': 'com.bigkraig.spotter',
}
ARCHIVE = """
if [[ "$1" == -exportArchive ]]; then exit 0; fi
while [[ "$1" != -archivePath ]]; do shift; done
mkdir -p "$2/Products/Applications/Example.app"
cp "$HOME/info" "$2/Products/Applications/Example.app/Info.plist"
"""


class PipelineTests(unittest.TestCase):
    def test_only_confirmed_uploads_are_queued(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            ios = home / 'ios'
            env = dict(HOME=tmp, PATH=tmp + ':/usr/bin:/bin', TMPDIR=tmp, ASC_ENV=str(home / 'env'))
            (home / 'env').write_text('ASC_KEY_ID=test\nASC_ISSUER_ID=test\nASC_KEY_PATH="$HOME/env"\n')
            for name, body in {
                'gh': 'echo true',
                'launchctl': 'if [[ "$1" == print && "$2" == gui/*/* ]]; then exit 1; fi',
                'xcodegen': 'exit 0',
                'xcrun': 'echo "$MARKER"; exit "$FAIL"',
                'xcodebuild': ARCHIVE,
            }.items():
                script = home / name
                script.write_text('#!/bin/bash\nset -eu\n' + body)
                script.chmod(0o700)
            # Only the upload script and the shared helpers are needed.
            (ios / 'scripts').mkdir(parents=True)
            script = ios / 'scripts/testflight.sh'
            shutil.copyfile(IOS / 'scripts/testflight.sh', script)
            shutil.copytree(IOS / 'TestFlightUpdates/Release', ios / 'TestFlightUpdates/Release')
            name, = [key for key in BUNDLES if f'-scheme {key} ' in script.read_text()]
            (ios / name).mkdir()
            (home / 'info').write_bytes(plistlib.dumps(dict(
                CFBundleIdentifier=BUNDLES[name], CFBundleVersion='12', CFBundleShortVersionString='1.1')))
            for fail, marker, success in [('1', 'UPLOAD SUCCEEDED', False), ('0', 'pending', False),
                                          ('0', 'UPLOAD SUCCEEDED', True)]:
                result = subprocess.run(['/bin/bash', str(script)], env=dict(env, FAIL=fail, MARKER=marker),
                                        cwd=home, capture_output=True)
                self.assertEqual(result.returncode == 0, success, result.stderr)
                jobs = list(home.glob('Library/LaunchAgents/*.plist'))
                self.assertEqual(len(jobs), int(success))
            args = plistlib.loads(jobs[0].read_bytes())['ProgramArguments']
            self.assertEqual(args[5:8], [BUNDLES[name], '1.1', '12'])


if __name__ == '__main__':
    unittest.main()
