"""Publish only builds available to the full TestFlight audience."""
import base64
import datetime as dt
import json
import os
import re
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request

API = 'https://api.appstoreconnect.apple.com/v1/'


def token():
    now = int(time.time())
    header = dict(alg='ES256', kid=os.environ['ASC_KEY_ID'], typ='JWT')
    claims = dict(iss=os.environ['ASC_ISSUER_ID'], iat=now, exp=now+600, aud='appstoreconnect-v1')

    def encode(data):
        return base64.urlsafe_b64encode(data).rstrip(b'=').decode()

    body = '.'.join(encode(json.dumps(part).encode()) for part in (header, claims))
    # Use the system Ruby OpenSSL bindings. Never put the key or token on argv.
    signature = subprocess.check_output(['/usr/bin/ruby', '-ropenssl', '-e', """
        key = OpenSSL::PKey.read(File.read(ENV.fetch('ASC_KEY_PATH')))
        sig = key.sign(OpenSSL::Digest::SHA256.new, STDIN.read)
        STDOUT.write(OpenSSL::ASN1.decode(sig).value.map { |v| v.value.to_s(2).rjust(32, "\\0") }.join)
    """], input=body.encode())
    return body + '.' + encode(signature)


def get(path, **params):
    url = API + path + '?' + urllib.parse.urlencode(params)
    result = []
    while url:
        if not url.startswith(API):
            raise ValueError('Unexpected pagination host')
        request = urllib.request.Request(url, headers={'Authorization': 'Bearer ' + token()})
        try:
            with urllib.request.urlopen(request, timeout=25) as response:
                page = json.load(response)
        except urllib.error.HTTPError as error:
            print(error.read().decode()[:500])
            raise
        rows = page['data']
        if not isinstance(rows, list):
            return rows
        result.extend(rows)
        url = None if 'limit' in params else page['links'].get('next')
    return result


def number(value):
    if not re.fullmatch(r'[0-9]+(?:\.[0-9]+){0,2}', value):
        raise ValueError('Invalid version: ' + value)
    return tuple(map(int, (value + '.0.0').split('.')[:3]))


def rank(release):
    return number(release['version']), number(release['build'])


def post(path, data, method='POST'):
    request = urllib.request.Request(API + path, method=method, data=json.dumps({'data': data}).encode(),
                                     headers={'Authorization': 'Bearer ' + token(),
                                              'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            response.read()
    except urllib.error.HTTPError as error:
        print(error.read().decode()[:1000])
        raise


def available(app, build_id, notes=None):
    groups = get('apps/' + app + '/betaGroups')
    if not groups:
        raise ValueError('No tester groups configured')
    prefix = 'builds/' + build_id + '/'
    states = get(prefix + 'buildBetaDetail')['attributes']
    external = any(not g['attributes']['isInternalGroup'] for g in groups)
    state = states['externalBuildState'] if external else states['internalBuildState']
    if state in ('BETA_REJECTED', 'EXPIRED', 'PROCESSING_EXCEPTION', 'NOT_APPLICABLE'):
        raise ValueError(state)
    ref = dict(type='builds', id=build_id)
    link = dict(build=dict(data=ref))
    if notes and external and state == 'READY_FOR_BETA_SUBMISSION':
        localizations = get(prefix + 'betaBuildLocalizations')
        if not any(row['attributes'].get('whatsNew') for row in localizations):
            english = next((row for row in localizations if row['attributes']['locale'] == 'en-US'), None)
            if english:
                post('betaBuildLocalizations/' + english['id'],
                     dict(type='betaBuildLocalizations', id=english['id'], attributes=dict(whatsNew=notes)),
                     method='PATCH')
            else:
                post('betaBuildLocalizations', dict(type='betaBuildLocalizations', relationships=link,
                                                    attributes=dict(locale='en-US', whatsNew=notes)))
    ready = True
    for group in groups:
        attrs = group['attributes']
        internal = attrs['isInternalGroup']
        if states['internalBuildState' if internal else 'externalBuildState'] != 'IN_BETA_TESTING':
            ready = False
        if internal and attrs.get('hasAccessToAllBuilds'):
            continue
        path = 'betaGroups/' + group['id'] + '/relationships/builds'
        if not any(row['id'] == build_id for row in get(path)):
            ready = False
            if notes:
                post(path, [ref])
    if notes and state == 'READY_FOR_BETA_SUBMISSION':
        post('betaAppReviewSubmissions', dict(type='betaAppReviewSubmissions', relationships=link))
    elif notes and state == 'READY_FOR_BETA_TESTING':
        post('buildBetaNotifications', dict(type='buildBetaNotifications', relationships=link))
    print('TestFlight state:', state)
    return ready


def lookup(bundle, version, build, notes=None):
    number(version)
    number(build)
    app, = get('apps', **{'filter[bundleId]': bundle})
    app_id = app['id']
    rows = get('builds', **{'filter[app]': app_id, 'filter[version]': build})
    for row in rows:
        attrs = row['attributes']
        if attrs['version'] != build:
            continue
        release = get('builds/' + row['id'] + '/preReleaseVersion')['attributes']
        if release['platform'] != 'IOS' or release['version'] != version:
            continue
        if attrs['expired'] or attrs['processingState'] in ('FAILED', 'INVALID'):
            raise ValueError('Build expired or rejected during processing')
        if attrs['processingState'] != 'VALID' or not available(app_id, row['id'], notes):
            return None
        expiry = dt.datetime.fromisoformat(attrs['expirationDate'].replace('Z', '+00:00'))
        if expiry <= dt.datetime.now(dt.timezone.utc):
            raise ValueError('Expired build')
        number(attrs['minOsVersion'])
        return dict(bundleID=bundle, appID=app_id, version=version, build=build,
                    minimumOS=attrs['minOsVersion'],
                    expires=expiry.astimezone(dt.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'))


REPO = 'bigkraig/k8s-birdstreetexotics'
FEED = 'manifests/landing/testflight.yaml'


def github(query, **variables):
    payload = json.dumps(dict(query=query, variables=variables)).encode()
    response = subprocess.check_output(['gh', 'api', '--hostname', 'github.com', 'graphql',
                                        '--input', '-'], input=payload)
    return json.loads(response)['data']


def publish(release):
    key = release['bundleID'] + '.json'
    for attempt in range(3):
        # Read the file and expected branch head from the same commit.
        head = github("""
            query($path: String!) {
              repository(owner:"bigkraig", name:"k8s-birdstreetexotics") {
                ref(qualifiedName:"refs/heads/main") {
                  target { ... on Commit { oid file(path:$path) { object { ... on Blob { text } } } } }
                }
              }
            }
        """, path=FEED)['repository']['ref']['target']
        manifest = json.loads(head['file']['object']['text'])
        if manifest['kind'] != 'ConfigMap' or manifest['metadata'] != dict(
                namespace='landing', name='landing-testflight'):
            raise ValueError('Unexpected GitOps target')
        data = manifest['data']
        current = json.loads(data.get(key, '{}'))
        if current and rank(current) >= rank(release):
            print('Feed already current or newer.')
            return
        data[key] = json.dumps(release, separators=(',', ':'))
        content = (json.dumps(manifest, indent=2) + '\n').encode()
        # GitHub signs createCommitOnBranch commits. Retry concurrent pushes
        # from the new head so another app's feed can never be overwritten.
        change = dict(branch=dict(repositoryNameWithOwner=REPO, branchName='main'),
                      expectedHeadOid=head['oid'],
                      fileChanges=dict(additions=[dict(path=FEED, contents=base64.b64encode(content).decode())]),
                      message=dict(headline=f"TestFlight: {key[:-5]} build {release['build']}"))
        try:
            result = github("""
                mutation($change: CreateCommitOnBranchInput!) {
                  createCommitOnBranch(input:$change) { commit { oid signature { isValid } } }
                }
            """, change=change)['createCommitOnBranch']['commit']
            if not (result['signature'] or {}).get('isValid'):
                raise RuntimeError('GitHub did not confirm a valid commit signature')
            print('Published ' + key + ' through GitOps at ' + result['oid'])
            return
        except subprocess.CalledProcessError:
            if attempt == 2:
                raise
            time.sleep(2)


if __name__ == '__main__':
    import sys
    bundle, version, build, notes = sys.argv[1:]
    try:
        result = lookup(bundle, version, build, notes)
        if result:
            publish(result)
        else:
            print('Pending processing or group access.')
            sys.exit(75)
    except ValueError as error:
        print(error)
        sys.exit(65)
