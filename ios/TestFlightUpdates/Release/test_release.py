import base64
import json
import plistlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import enqueue
import publish


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.state = 'READY_FOR_BETA_SUBMISSION'
        self.groups = [dict(id='team', attributes=dict(isInternalGroup=True, hasAccessToAllBuilds=True)),
                       dict(id='beta', attributes=dict(isInternalGroup=False))]
        self.assigned = []
        self.localizations = []
        self.build = dict(id='b', attributes=dict(version='10', expired=False, processingState='VALID',
                                                  minOsVersion='17.1', expirationDate='2099-01-01T00:00:00Z'))

    def get(self, path, **filters):
        return {
            'apps': [dict(id='123')],
            'builds': [self.build],
            'builds/b/preReleaseVersion': dict(attributes=dict(platform='IOS', version='1.1')),
            'apps/123/betaGroups': self.groups,
            'builds/b/buildBetaDetail': dict(attributes=dict(internalBuildState='IN_BETA_TESTING',
                                                             externalBuildState=self.state)),
            'builds/b/betaBuildLocalizations': self.localizations,
            'betaGroups/beta/relationships/builds': self.assigned,
        }[path]

    def lookup(self):
        with patch.object(publish, 'get', self.get):
            return publish.lookup('example.app', '1.1', '10', 'Check sign-in')

    @patch.object(publish, 'post')
    def test_external_review(self, post):
        self.assertIsNone(self.lookup())
        self.assertEqual([c.args[0] for c in post.call_args_list], [
            'betaBuildLocalizations', 'betaGroups/beta/relationships/builds', 'betaAppReviewSubmissions'])
        post.reset_mock()
        self.assigned = [dict(id='b')]
        self.state = 'WAITING_FOR_BETA_REVIEW'
        self.assertIsNone(self.lookup())
        self.state = 'IN_BETA_TESTING'
        self.assertEqual(self.lookup()['build'], '10')
        post.assert_not_called()
        self.assigned = []
        self.assertIsNone(self.lookup())

    @patch.object(publish, 'post')
    def test_internal_and_wrong_build(self, post):
        self.groups.pop()
        self.assertEqual(self.lookup()['appID'], '123')
        self.build['attributes']['version'] = '11'
        self.assertIsNone(self.lookup())
        self.build['attributes'].update(version='10', expired=True)
        with self.assertRaises(ValueError):
            self.lookup()
        post.assert_not_called()

    @patch.object(publish, 'post')
    def test_existing_empty_notes(self, post):
        self.localizations = [dict(id='english', attributes=dict(locale='en-US', whatsNew=None))]
        self.assertIsNone(self.lookup())
        call = post.call_args_list[0]
        self.assertEqual(call.args[0], 'betaBuildLocalizations/english')
        self.assertEqual(call.kwargs['method'], 'PATCH')

    @patch.object(publish, 'github')
    def test_no_downgrade_and_empty_feed(self, github):
        self.groups.pop()
        release = self.lookup()
        feed = dict(kind='ConfigMap', metadata=dict(namespace='landing', name='landing-testflight'),
                    data={'example.app.json': '{}', 'other.json': 'unchanged'})
        def remote():
            head = dict(oid='test', file=dict(object=dict(text=json.dumps(feed))))
            return dict(repository=dict(ref=dict(target=head)))
        signed = dict(oid='new', signature=dict(isValid=True))
        github.side_effect = [remote(), dict(createCommitOnBranch=dict(commit=signed))]
        publish.publish(release)
        change = github.call_args.kwargs['change']
        self.assertEqual(change['expectedHeadOid'], 'test')
        feed = json.loads(base64.b64decode(change['fileChanges']['additions'][0]['contents']))
        github.side_effect = None
        self.assertEqual(feed['data']['other.json'], 'unchanged')
        github.return_value = remote()
        github.reset_mock()
        publish.publish(dict(release, build='9'))
        github.assert_called_once()

    def test_archive_identity(self):
        with tempfile.TemporaryDirectory() as root:
            app = Path(root, 'Products/Applications/App.app')
            app.mkdir(parents=True)
            (app / 'Info.plist').write_bytes(plistlib.dumps(dict(
                CFBundleIdentifier='example.app', CFBundleVersion='12', CFBundleShortVersionString='1.1')))
            config = enqueue.job('/example/env', root, 'example.app')
            self.assertEqual(config['ProgramArguments'][5:8], ['example.app', '1.1', '12'])
            self.assertNotIn('ASC_KEY_ID', plistlib.dumps(config).decode())
            with self.assertRaises(ValueError):
                enqueue.job('/example/env', root, 'another.app')


if __name__ == '__main__':
    unittest.main()
