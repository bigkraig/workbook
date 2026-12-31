"""One per-upload launch agent. Persist pending review across logout/reboot."""
import os
import plistlib
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
HOME = Path.home()
DOMAIN = f'gui/{os.getuid()}'
AGENTS = HOME / 'Library/LaunchAgents'


def job(env, archive, expected):
    info, = Path(archive).glob('Products/Applications/*.app/Info.plist')
    with info.open('rb') as stream:
        app = plistlib.load(stream)
    bundle = app['CFBundleIdentifier']
    version, build = app['CFBundleShortVersionString'], app['CFBundleVersion']
    if bundle != expected:
        raise ValueError('Unexpected archived bundle')
    from publish import number
    number(version)
    number(build)
    label = f'com.birdstreetexotics.testflight.{bundle}.{version}-{build}'
    log = str(HOME / 'Library/Logs' / (label + '.log'))
    notes = os.getenv('TESTFLIGHT_NOTES') or f'Test the main workflows and report regressions in {version} ({build}).'
    args = ['/bin/bash', str(HERE / 'retry.sh'), label, str(int(time.time())), env,
            bundle, version, build, notes]
    return dict(Label=label, ProgramArguments=args, EnvironmentVariables={'PATH': os.environ['PATH']},
                StandardOutPath=log, StandardErrorPath=log, RunAtLoad=True, StartInterval=900)


def main():
    if sys.argv[1] == '--check':
        if not Path(sys.argv[2]).is_file():
            sys.exit('Set ASC_ENV to the persistent team key environment file for review retries.')
        subprocess.run(['launchctl', 'print', DOMAIN], stdout=subprocess.DEVNULL, check=True)
        return
    config = job(*sys.argv[1:])
    AGENTS.mkdir(parents=True, exist_ok=True)
    path = AGENTS / (config['Label'] + '.plist')
    if path.exists():
        if plistlib.loads(path.read_bytes())['ProgramArguments'][4:8] != config['ProgramArguments'][4:8]:
            sys.exit('Conflicting pending job')
    else:
        with path.open('xb') as stream:
            plistlib.dump(config, stream)
    target = DOMAIN + '/' + config['Label']
    if subprocess.run(['launchctl', 'print', target], stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL).returncode:
        subprocess.run(['launchctl', 'bootstrap', DOMAIN, str(path)], check=True)
    print('Queued TestFlight distribution. Progress log:', config['StandardOutPath'])


if __name__ == '__main__':
    main()
