import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import {
  MAX_MOBILE_IMPORT_FILE_BYTES,
  MobileImportFileTooLarge,
  readMobileImportFile,
} from '../src/lib/features/mobile-v2/import-file.ts';

test('the V2 picker passes the user-selected content through unchanged', async () => {
  const content = '  {"outbounds":[]}\n';
  const file = { name: 'config.json', size: content.length, text: async () => content };
  assert.deepEqual(await readMobileImportFile(file), { name: file.name, sizeKb: 1, content });
});

test('an oversized V2 picker selection is rejected before reading content', async () => {
  let reads = 0;
  const file = {
    name: 'large.txt',
    size: MAX_MOBILE_IMPORT_FILE_BYTES + 1,
    text: async () => { reads++; return ''; },
  };
  await assert.rejects(readMobileImportFile(file), MobileImportFileTooLarge);
  assert.equal(reads, 0);
  const atLimit = { ...file, size: MAX_MOBILE_IMPORT_FILE_BYTES };
  await readMobileImportFile(atLimit);
  assert.equal(reads, 1);
});

test('a revoked or failed picker read cannot produce an import payload', async () => {
  const denied = new Error('permission revoked');
  await assert.rejects(readMobileImportFile({
    name: 'config.yaml',
    size: 512,
    text: async () => { throw denied; },
  }), (error) => error === denied);
});
