// Policy assertions over controlled workflow blocks; GitHub remains the YAML/expression executor.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import test from 'node:test';
const read = name => readFileSync(new URL(`../.github/workflows/${name}`,import.meta.url),'utf8');
function job(source,id) {
  const result=source.match(new RegExp(`^  ${id}:\\n([\\s\\S]*?)(?=^  [a-z][a-z0-9-]*:|$(?![\\s\\S]))`,'m'));
  assert(result,`missing original check: ${id}`);
  return result[1];
}
const androidTest = read('android-arm64-test.yml');
const androidPreview = read('android-apk.yml');
function checkAndroidCore(arm,preview) {
  const pin = arm.match(/^      CORE_SHA: ([a-f0-9]{40})$/m)?.[1];
  assert.ok(pin && !/^0+$/.test(pin),'use a full nonzero Core commit');
  assert.equal(preview.match(/\bCORE_REV\s*(?::\s|=)/g)?.length,1);
  assert.equal(preview.match(/^env:\n  CORE_REV: (.+)$/m)?.[1],pin,'align CORE_REV with ARM64 CORE_SHA');
  const build = job(preview,'build');
  assert.ok(build.includes(`        uses: actions/checkout@v4
        with:
          repository: \${{ github.repository_owner }}/core
          ref: \${{ env.CORE_REV }}
          path: core
          persist-credentials: false`),'check out sibling Core at CORE_REV');
  const features = arm.match(/^      ZNET_MOBILE_RUNTIME_FEATURES: ([a-z0-9,-]+)$/m)?.[1];
  assert.ok(features,'declare ARM64 runtime features');
  for (const source of [arm,preview]) {
    assert.equal(source.match(/\bZNET_MOBILE_RUNTIME_FEATURES\s*[:=]/g)?.length,1);
  }
  assert.equal(preview.match(/^  ZNET_MOBILE_RUNTIME_FEATURES: (.+)$/m)?.[1],features,'align Android runtime features');
  assert.match(build,/^        run: bash scripts\/ci-android-core\.sh$/m);
  const script = readFileSync(new URL('./ci-android-core.sh',import.meta.url),'utf8');
  assert.match(script,/^  --features "\$ZNET_MOBILE_RUNTIME_FEATURES" /m);
  assert.match(arm,/^            --extra-features "\$ZNET_MOBILE_RUNTIME_FEATURES" /m);
  assert.match(arm,/^            --features "\$ZNET_MOBILE_RUNTIME_FEATURES" /m);
}
test('Android workflows share a pinned sibling Core and runtime features',()=>{
  checkAndroidCore(androidTest,androidPreview);
  for (const [before,after] of [
    [/CORE_REV: .+/,`CORE_REV: ${'b'.repeat(40)}`], ['env.CORE_REV','github.sha'],
    ['github.repository_owner','other'], ['path: core','path: other'],
    ['ZNET_MOBILE_RUNTIME_FEATURES: ','ZNET_MOBILE_RUNTIME_FEATURES: extra,'],
    ['CARGO_INCREMENTAL:', 'ZNET_MOBILE_RUNTIME_FEATURES: other\n      CARGO_INCREMENTAL:'],
  ]) assert.throws(()=>checkAndroidCore(androidTest,androidPreview.replace(before,after)),assert.AssertionError);
});
function checkTestApk(source) {
  assert.equal(source.slice(source.indexOf('on:'),source.indexOf('    runs-on:')), `on:
  push:
    branches: [feat/mobile-ui-v2]

permissions:
  contents: read

jobs:
  test-apk:
    if: github.event_name == 'push' && github.ref == 'refs/heads/feat/mobile-ui-v2' && github.event.deleted == false && github.event.repository.name == 'znet-sink'
`);
  assert.doesNotMatch(source,/continue-on-error|always\(|secrets\.|: write|workflow_dispatch|pull_request|gh release/i);
  assert.equal(source.match(/persist-credentials: false/g)?.length,2);
  assert.match(job(source,'test-apk').split('    steps:')[0],/^    env:\n      ZNET_MOBILE_ONLY: '1'$/m);
  assert.equal(source.match(/ZNET_MOBILE_ONLY/g)?.length,1);
  const inventory = 'build/license-inventory.frontend.json';
  const lines = source.split('\n');
  let cursor = -1;
  for (const command of [
    'node --test scripts/test-workflow-policy.mjs',
    'pnpm build',
    `sha256sum ${inventory} >> "$RUNNER_TEMP/inputs.sha256"`,
    ...['ZNET_LICENSE_FRONTEND','ORG_GRADLE_PROJECT_znetLicenseFrontendInventory'].map(
      key=>`echo "${key}=$GITHUB_WORKSPACE/znet-sink/${inventory}" >> "$GITHUB_ENV"`),
    'pnpm tauri android build --apk --target aarch64 --ci -- --locked --config "$gui_link_config"',
    `node scripts/license-artifact.mjs --apk "$apk" --frontend ${inventory} --output android-host-evidence/license-inventory.actual.json --receipt android-host-evidence/license-artifact-receipt.json`,
    'sha256sum --check --quiet "$RUNNER_TEMP/inputs.sha256"',
  ]) {
    cursor = lines.indexOf(`          ${command}`,cursor+1);
    assert.notEqual(cursor,-1,`missing or out-of-order mobile build guard: ${command}`);
  }
  assert.equal(source.match(/\bCORE_(?:REF|SHA)\s*[:=]/g)?.length,2);
  assert.match(source,/^      CORE_REF: refs\/heads\/feat\/android-mobile-core$/m);
  assert.match(source,/^      CORE_SHA: (?!0{40}$)[a-f0-9]{40}$/m);
  assert.equal(source.match(/\b[0-9a-f]{40}\b/gi)?.length,1);
  const preflight = source.slice(0,source.indexOf('uses: actions/checkout'));
  assert.doesNotMatch(preflight,/run_attempt|vars\./i);
  for (const guard of [
    `test "$GITHUB_REPOSITORY_ID" = '1263721683'`, 'core="$GITHUB_REPOSITORY_OWNER/core"',
    '"$GITHUB_API_URL/repos/$core"', 'select(.full_name == $repo) | .id', `test "$repo_id" = '1487138509'`,
    'git ls-remote --exit-code --refs "$GITHUB_SERVER_URL/$core.git" "$CORE_REF"',
    `test "$head" = "$CORE_SHA"$'\\t'"$CORE_REF"`,
  ]) assert.ok(preflight.includes(guard), `missing repository check: ${guard}`);
  for (const required of [
    'echo "run=$GITHUB_RUN_ID attempt=$GITHUB_RUN_ATTEMPT"', 'echo "core_ref=$CORE_REF"', 'echo "core=$CORE_SHA"',
    'ref: ${{ github.sha }}', 'repository: ${{ github.repository_owner }}/core', 'ref: ${{ env.CORE_SHA }}',
    'test "$(git rev-parse HEAD)" = "$GITHUB_SHA"', 'test "$(git -C ../core rev-parse HEAD)" = "$CORE_SHA"',
    'pnpm install --frozen-lockfile', 'sha256sum --check --quiet "$RUNNER_TEMP/inputs.sha256"',
    ':app:testUniversalReleaseUnitTest :znet-native-io:testReleaseUnitTest', 'scripts/license-artifact.mjs --apk',
    `node scripts/version-manifests.mjs check "$(node -p 'require("./package.json").version')"`,
    'ZNET_RELEASE_SYMBOLS=$RUNNER_TEMP/native-symbols',
    'scripts/verify-unsigned-android-apk.py "$apk" --symbols "$ZNET_RELEASE_SYMBOLS/universalRelease"',
    'RUNNER_TEMP="$PWD/android-host-evidence" python3 scripts/audit-local-android-release.py "$apk"',
    'cmp badging.txt "$GITHUB_WORKSPACE/znet-sink/android-host-evidence/package-badging.txt"',
    `assert version.groups() == (audit['code'], audit['name'])`, `info['buildId'], info['packedSha256']`,
    'assert count > 0', 'android:testOnly', 'sha256sum --check input.sha256', 'env -i PATH=',
    "grep -Fxq 'Number of signers: 1'", "grep -Fxq 'Verified using v2 scheme (APK Signature Scheme v2): true'",
    'apksigner" verify --verbose --print-certs', 'grep -Fxq "Signer #1 certificate SHA-256 digest: $cert"',
    "assert entries('unsigned.apk') == entries('test.apk')", 'test -s test.apk', 'test -s summary.txt',
  ]) assert.ok(source.includes(required), `missing test APK guard: ${required}`);
  assert.equal(source.match(/--locked/g)?.length,4);
  assert.equal(source.slice(source.indexOf('      - uses: actions/upload-artifact')).trimEnd(), `      - uses: actions/upload-artifact@v4
        with:
          name: android-arm64-test
          path: |
            \${{ runner.temp }}/test-apk/test.apk
            \${{ runner.temp }}/test-apk/summary.txt
          if-no-files-found: error
          retention-days: 1`);
}
test('only the mobile branch push may produce an ephemeral test APK and summary',()=>{
  checkTestApk(androidTest);
  for (const [before,after] of [
    ['feat/mobile-ui-v2]', 'feat/mobile-ui-v20]'], ['refs/heads/', 'refs/tags/'], ["'push'", "'pull_request'"],
    ['deleted == false','deleted == true'], ["'znet-sink'", "'other'"], ['contents: read','contents: write'],
    ['github.repository_owner','other'], ['persist-credentials: false','persist-credentials: true'],
    ["ZNET_MOBILE_ONLY: '1'", "ZNET_MOBILE_ONLY: '0'"],
    ['pnpm tauri android build','ZNET_MOBILE_ONLY=0 pnpm tauri android build'],
    ['sha256sum build/license-inventory','sha256sum build/other'],
    ['ZNET_LICENSE_FRONTEND=', 'OTHER='], ['znetLicenseFrontendInventory=', 'other='],
    ['--frontend build/', '--frontend other/'],
    ['test "$(git -C ../core rev-parse HEAD)"','echo'], ['grep -Fxq','echo'], ['test -s summary.txt','true'],
    ['/test-apk/test.apk','/test-apk/*'], ['if-no-files-found: error','if-no-files-found: warn'],
  ]) assert.throws(()=>checkTestApk(androidTest.replace(before,after)),assert.AssertionError,before);
});
test('one reviewed core pin binds both the branch head and checkout on every attempt',()=>{
  const pin = androidTest.match(/^      CORE_SHA: (.+)$/m)[1];
  checkTestApk(androidTest.replace(pin,'a'.repeat(40)));
  for (const [before,after] of [
    [pin,pin.slice(0,8)], [pin,'0'.repeat(40)], [pin,`${pin}\n      CORE_SHA: ${pin}`],
    ['feat/android-mobile-core','feat/android-mobile-core-next'], ['GITHUB_REPOSITORY_ID','OTHER_ID'],
    ['1263721683','1263721684'], ['1487138509','1487138510'], ['1487138509','${{ vars.ANDROID_CORE_REPOSITORY_ID }}'],
    ['$GITHUB_REPOSITORY_OWNER/core','other/core'], ['test "$repo_id"','echo'],
    ['test "$head" =','test "$head" !='], ['test "$head"','test "$GITHUB_RUN_ATTEMPT" != 1 || test "$head"'],
    ['ref: ${{ env.CORE_SHA }}','ref: ${{ env.CORE_REF }}'], ['head=$(git','CORE_SHA=$(git'],
  ]) assert.throws(()=>checkTestApk(androidTest.replace(before,after)),assert.AssertionError);
});
test('missing release, source, unit or signer evidence blocks the test APK',()=>{
  for (const guard of [
    'version-manifests.mjs check', '--symbols', 'audit-local-android-release.py', 'cmp badging.txt',
    'assert version.groups()', 'assert count > 0', 'packedSha256', 'Number of signers: 1',
    'android:testOnly', 'APK Signature Scheme v2',
  ]) assert.throws(()=>checkTestApk(androidTest.replace(guard,'')),assert.AssertionError,guard);
});
const manual = {
  'android-debug-host.yml':['debug-arm64-host'],
  'android-unsigned-host.yml':['unsigned-arm64-host'],
  'ios-app-host.yml':['simulator-application','device-application'],
  'mobile-host.yml':['shared-android-target','shared-ios-target','ios-embedded-runtime','android-rust-host'],
  'native-documents.yml':['android-keystore-runtime','android-library','ios-unsigned-library'],
};
test('mobile checks preserve their events and identities, with explicit manual-only job admission',()=>{
  for(const [name,ids] of Object.entries(manual)) {
    const source=read(name);
    const events=source.match(/^on:\n([\s\S]*?)(?=^\S)/m)?.[1];
    assert(events,`${name}: missing event declaration`);
    for(const event of ['pull_request','push','workflow_dispatch'])assert.match(events,new RegExp(`^  ${event}:`,'m'));
    for(const id of ids) {
      const body=job(source,id);
      assert.match(body,/^    name: .+/m);
      assert.doesNotMatch(body.match(/^    name: .+/m)[0],/matrix\./,'skipped checks must keep concrete names');
      assert.match(body,/^    if: github\.event_name == 'workflow_dispatch'$/m);
      assert.doesNotMatch(body,/continue-on-error:\s*true/);
    }
  }
  for(const target of ['simulator','device']) {
    assert.match(job(read('ios-app-host.yml'),`${target}-application`),new RegExp(`^    name: Complete iOS App \\(${target}, no signing identity\\)$`,'m'));
  }
  for(const [id,target] of [['shared-android-target','aarch64-linux-android'],['shared-ios-target','aarch64-apple-ios']]) {
    assert.match(job(read('mobile-host.yml'),id),new RegExp(`^    name: Shared Rust \\(${target}\\)$`,'m'));
  }
});
test('routine host policies and real desktop/browser gates remain executable and strict',()=>{
  for(const [name,id] of [['mobile-host.yml','embedded-runtime'],['native-documents.yml','jvm-policy'],['native-documents.yml','swift-policy']]) {
    const body=job(read(name),id);
    assert.match(body,/^    needs: change-scope$/m);
    assert.match(body,/^    if: needs\.change-scope\.outputs\.scope != 'docs'$/m);
    assert.doesNotMatch(body,/continue-on-error:\s*true/);
    assert.doesNotMatch(body,/sdkmanager|android-emulator-runner|xcodebuild|tauri (?:ios|android) build/);
  }
  const gate=job(read('ci.yml'),'ui-controls');
  assert.match(gate,/needs: \[change-scope, ui-browser\]/);
  assert.match(gate,/^    if: always\(\)$/m);
  assert.match(gate,/test "\$SCOPE_RESULT" = success/);
  assert.match(gate,/docs:skipped\|full:success\) exit 0/);
  assert.doesNotMatch(gate,/needs:.*(?:android|ios|mobile|native)/);
  const ci=read('ci.yml');
  for(const id of ['shared-client-core','product-composition','frontend','ui-browser','windows-client-core','windows-zero-dns-contract','download-contracts']) {
    const body=job(ci,id);
    assert.match(body,/^    needs: change-scope$/m);
    assert.match(body,/^    if: needs\.change-scope\.outputs\.scope != 'docs'$/m);
  }
});
