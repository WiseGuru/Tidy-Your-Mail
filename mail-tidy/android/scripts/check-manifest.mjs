// Release gate: fails when the merged manifest (the app's own plus everything its libraries merge
// in) declares a permission, an exported component or an application flag that
// scripts/manifest-policy.json does not allow. A library update is the usual way one appears.
//
//   gradlew :app:processReleaseManifest
//   node scripts/check-manifest.mjs [path/to/merged/AndroidManifest.xml]
//
// Exits 1 on any violation. The reasons for what is allowed are in docs/SECURITY.md.

import { readFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REPO_ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const POLICY_PATH = join(REPO_ROOT, 'scripts', 'manifest-policy.json');
const DEFAULT_MANIFEST = join(
  REPO_ROOT,
  'app/build/intermediates/merged_manifests/release/processReleaseManifest/AndroidManifest.xml',
);
const COMPONENT_TAGS = ['activity', 'activity-alias', 'service', 'receiver', 'provider'];
const PERMISSION_TAGS = ['uses-permission', 'uses-permission-sdk-23', 'permission'];

/** Every start tag of the given names, as { tag, attrs } with the `android:` prefix dropped. */
export function readTags(xml, tagNames) {
  const withoutComments = xml.replace(/<!--[\s\S]*?-->/g, '');
  const pattern = new RegExp(`<(${tagNames.join('|')})(?=[\\s/>])([^>]*)>`, 'g');
  return [...withoutComments.matchAll(pattern)].map(([, tag, body]) => ({ tag, attrs: readAttributes(body) }));
}

function readAttributes(body) {
  const attrs = {};
  for (const [, name, value] of body.matchAll(/([\w:.-]+)\s*=\s*"([^"]*)"/g)) {
    attrs[name.replace(/^android:/, '')] = value;
  }
  return attrs;
}

/** The list of policy violations in a merged manifest; empty when it conforms. */
export function findViolations(xml, policy) {
  const [manifest] = readTags(xml, ['manifest']);
  const applicationId = manifest?.attrs.package ?? '';
  const expand = (name) => name.replaceAll('${applicationId}', applicationId);
  const allowedPermissions = new Set(policy.allowedPermissions.map(expand));
  const violations = [];

  for (const { tag, attrs } of readTags(xml, PERMISSION_TAGS)) {
    if (!allowedPermissions.has(attrs.name)) violations.push(`<${tag}> ${attrs.name} is not in allowedPermissions`);
  }

  for (const { tag, attrs } of readTags(xml, COMPONENT_TAGS)) {
    if (attrs.exported === undefined) {
      violations.push(`<${tag}> ${attrs.name} does not state android:exported`);
    } else if (attrs.exported === 'true') {
      const allowed = policy.allowedExported.find((entry) => entry.tag === tag && entry.name === attrs.name);
      if (!allowed) {
        violations.push(`<${tag}> ${attrs.name} is exported but not in allowedExported`);
      } else if (allowed.permission && allowed.permission !== attrs.permission) {
        violations.push(`<${tag}> ${attrs.name} must be guarded by ${allowed.permission}`);
      }
    }
  }

  const [application] = readTags(xml, ['application']);
  for (const [attribute, required] of Object.entries(policy.requiredApplicationAttributes)) {
    if (application?.attrs[attribute] !== required) {
      violations.push(`<application> android:${attribute} must be "${required}"`);
    }
  }
  for (const attribute of policy.forbiddenTrueApplicationAttributes) {
    if (application?.attrs[attribute] === 'true') violations.push(`<application> android:${attribute} must not be true`);
  }
  return violations;
}

async function main(argv) {
  const manifestPath = argv[0] ?? DEFAULT_MANIFEST;
  const policy = JSON.parse(await readFile(POLICY_PATH, 'utf8'));
  const violations = findViolations(await readFile(manifestPath, 'utf8'), policy);
  if (violations.length === 0) {
    console.log(`manifest conforms to scripts/manifest-policy.json (${manifestPath})`);
    return;
  }
  console.error(`manifest policy violations in ${manifestPath}:`);
  for (const violation of violations) console.error(`  - ${violation}`);
  process.exit(1);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
