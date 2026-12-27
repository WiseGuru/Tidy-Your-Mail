import assert from 'node:assert/strict';
import { test } from 'node:test';

import { findViolations, readTags } from './check-manifest.mjs';

const policy = {
  allowedPermissions: ['${applicationId}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'],
  allowedExported: [
    { tag: 'activity', name: 'app.example.MainActivity' },
    { tag: 'receiver', name: 'lib.ProfileReceiver', permission: 'android.permission.DUMP' },
  ],
  requiredApplicationAttributes: { allowBackup: 'false' },
  forbiddenTrueApplicationAttributes: ['debuggable', 'usesCleartextTraffic'],
};

function manifest({ permissions = '', application = 'android:allowBackup="false"', components = '' } = {}) {
  return `<?xml version="1.0"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="app.example">
  ${permissions}
  <application ${application}>
    <activity android:name="app.example.MainActivity" android:exported="true" />
    ${components}
  </application>
</manifest>`;
}

test('a conforming manifest has no violations', () => {
  const xml = manifest({
    permissions: `<permission android:name="app.example.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION" />
      <uses-permission android:name="app.example.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION" />`,
    components: `<provider android:name="lib.Init" android:exported="false" />
      <receiver android:name="lib.ProfileReceiver" android:exported="true" android:permission="android.permission.DUMP" />`,
  });

  assert.deepEqual(findViolations(xml, policy), []);
});

test('a platform permission merged in by a library is a violation', () => {
  const xml = manifest({ permissions: '<uses-permission android:name="android.permission.INTERNET" />' });

  assert.deepEqual(findViolations(xml, policy), [
    '<uses-permission> android.permission.INTERNET is not in allowedPermissions',
  ]);
});

test('an unlisted exported component is a violation', () => {
  const xml = manifest({ components: '<service android:name="lib.Sync" android:exported="true" />' });

  assert.deepEqual(findViolations(xml, policy), ['<service> lib.Sync is exported but not in allowedExported']);
});

test('an allowed exported component that lost its permission guard is a violation', () => {
  const xml = manifest({ components: '<receiver android:name="lib.ProfileReceiver" android:exported="true" />' });

  assert.deepEqual(findViolations(xml, policy), [
    '<receiver> lib.ProfileReceiver must be guarded by android.permission.DUMP',
  ]);
});

test('a component that does not state exported is a violation', () => {
  const xml = manifest({ components: '<receiver android:name="lib.Implicit" />' });

  assert.deepEqual(findViolations(xml, policy), ['<receiver> lib.Implicit does not state android:exported']);
});

test('backup must be off and debuggable and cleartext must not be on', () => {
  const xml = manifest({ application: 'android:allowBackup="true" android:debuggable="true"' });

  assert.deepEqual(findViolations(xml, policy), [
    '<application> android:allowBackup must be "false"',
    '<application> android:debuggable must not be true',
  ]);
});

test('a missing allowBackup attribute is a violation, since the platform default is on', () => {
  assert.deepEqual(findViolations(manifest({ application: '' }), policy), [
    '<application> android:allowBackup must be "false"',
  ]);
});

test('a commented-out declaration is not read', () => {
  const xml = manifest({ permissions: '<!-- <uses-permission android:name="android.permission.CAMERA" /> -->' });

  assert.deepEqual(findViolations(xml, policy), []);
});

test('readTags does not confuse a tag with one that merely starts the same way', () => {
  const tags = readTags('<activity-alias android:name="a" /><activity android:name="b"></activity>', ['activity']);

  assert.deepEqual(tags, [{ tag: 'activity', attrs: { name: 'b' } }]);
});
