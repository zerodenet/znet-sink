import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildReleaseNotesView,
  dropRedundantTitle,
  parseReleaseNoteInlines,
  parseReleaseNotes,
  previewReleaseNotes,
  releaseNoteInlineText,
  RELEASE_NOTES_PREVIEW_CHARS,
  RELEASE_NOTES_PREVIEW_ROWS,
} from '../src/lib/features/mobile-v2/release-notes.ts';
import {
  LONG_RELEASE_NOTES,
  SHORT_RELEASE_NOTES,
  UNSAFE_RELEASE_NOTES,
} from '../tests/ui-controls/release-notes-fixtures.ts';

const allText = (blocks) =>
  blocks
    .map((block) =>
      block.kind === 'code'
        ? block.text
        : block.kind === 'list'
          ? block.items.map((item) => releaseNoteInlineText(item.inlines)).join('\n')
          : releaseNoteInlineText(block.inlines),
    )
    .join('\n');

const rowCount = (blocks) =>
  blocks.reduce((sum, block) => sum + (block.kind === 'list' ? block.items.length : 1), 0);

test('Markdown markers become structure instead of visible source', () => {
  const blocks = parseReleaseNotes(LONG_RELEASE_NOTES);
  const text = allText(blocks);
  assert.doesNotMatch(text, /(^|\n)#{1,6}\s/);
  assert.doesNotMatch(text, /\|---|\*\*/);
  const headings = blocks.filter((b) => b.kind === 'heading').map((b) => [b.level, releaseNoteInlineText(b.inlines)]);
  assert.deepEqual(headings.slice(0, 3), [
    [1, 'ZNet Sink v0.0.1'],
    [2, 'Capabilities'],
    [3, 'Everyday connections'],
  ]);
  // The Markdown table becomes one list row per platform, without pipes.
  const table = blocks.find((b) => b.kind === 'list' && releaseNoteInlineText(b.items[0].inlines).startsWith('Windows'));
  assert.equal(table.items.length, 4);
  assert.equal(releaseNoteInlineText(table.items[0].inlines), 'Windows x86_64 · .exe (NSIS) or .msi');
  // Inline code is kept as a code span.
  assert.ok(table.items[0].inlines.some((span) => span.kind === 'code' && span.text === '.exe'));
});

test('a leading heading that repeats the shown version is dropped, other headings stay', () => {
  const long = dropRedundantTitle(parseReleaseNotes(LONG_RELEASE_NOTES), '0.0.1');
  assert.equal(long[0].kind, 'paragraph');
  const short = dropRedundantTitle(parseReleaseNotes(SHORT_RELEASE_NOTES), '0.0.2-rc.202611170914');
  assert.equal(releaseNoteInlineText(short[0].inlines), '🐛 Bug Fixes');
  const other = dropRedundantTitle(parseReleaseNotes('# What changed\n\nText'), '0.0.1');
  assert.equal(releaseNoteInlineText(other[0].inlines), 'What changed');
  assert.equal(dropRedundantTitle(parseReleaseNotes('# v0.0.10\n\nx'), '0.0.1')[0].kind, 'heading');
});

test('long notes preview whole blocks only and never end on a heading', () => {
  const view = buildReleaseNotesView(LONG_RELEASE_NOTES, '0.0.1');
  assert.equal(view.hasMore, true);
  assert.ok(view.preview.length >= 1);
  assert.notEqual(view.preview.at(-1).kind, 'heading');
  assert.ok(rowCount(view.preview) <= RELEASE_NOTES_PREVIEW_ROWS);
  // Every previewed paragraph is identical to the full one: nothing is cut mid-sentence.
  view.preview.forEach((block, index) => {
    if (block.kind !== 'list') assert.deepEqual(block, view.blocks[index]);
  });
  // Full view keeps the last paragraph intact.
  assert.match(releaseNoteInlineText(view.blocks.at(-1).inlines), /normal installation acceptance requirements\.$/);
});

test('short notes show completely without an expand control', () => {
  const view = buildReleaseNotesView(SHORT_RELEASE_NOTES, '0.0.2-rc.202611170914');
  assert.equal(view.hasMore, false);
  assert.deepEqual(view.preview, view.blocks);
  assert.equal(rowCount(view.blocks), 5);
});

test('empty and whitespace-only notes produce no blocks', () => {
  for (const notes of [null, undefined, '', '   \n\n', '<!-- only a comment -->', '# v0.0.1']) {
    const view = buildReleaseNotesView(notes, '0.0.1');
    assert.deepEqual(view.blocks, [], String(notes));
    assert.equal(view.hasMore, false);
  }
});

test('a list longer than the row budget is split between items, not inside one', () => {
  const notes = Array.from({ length: 12 }, (_, i) => `- change ${i + 1}`).join('\n');
  const view = buildReleaseNotesView(notes, null);
  assert.equal(view.hasMore, true);
  assert.equal(rowCount(view.preview), RELEASE_NOTES_PREVIEW_ROWS);
  assert.deepEqual(
    view.preview[0].items.map((item) => releaseNoteInlineText(item.inlines)),
    ['change 1', 'change 2', 'change 3', 'change 4', 'change 5', 'change 6'],
  );
});

test('a single oversized paragraph is still shown whole in the preview', () => {
  const huge = 'word '.repeat(RELEASE_NOTES_PREVIEW_CHARS);
  const view = buildReleaseNotesView(`${huge}\n\nsecond`, null);
  assert.equal(view.preview.length, 1);
  assert.equal(releaseNoteInlineText(view.preview[0].inlines), huge.trim());
  assert.equal(view.hasMore, true);
});

test('raw HTML, scripts, images and link targets never reach the output', () => {
  const blocks = parseReleaseNotes(UNSAFE_RELEASE_NOTES);
  const text = allText(blocks);
  assert.doesNotMatch(text, /<img|<script|<b |onerror|onclick|javascript:|__releaseNotesXss|https?:\/\//);
  assert.match(text, /a link\./);
  assert.match(text, /remote image/);
  assert.match(text, /item one/);
  // Inline code keeps literal angle brackets as text (rendered escaped by Svelte).
  const inlines = parseReleaseNoteInlines('use `inline <code>` here');
  assert.deepEqual(inlines, [
    { kind: 'text', text: 'use ' },
    { kind: 'code', text: 'inline <code>' },
    { kind: 'text', text: ' here' },
  ]);
});

test('fenced code keeps its text and ordered lists keep their kind', () => {
  const blocks = parseReleaseNotes('1. first\n2. second\n\n```sh\nzero --version\n```');
  assert.equal(blocks[0].kind, 'list');
  assert.equal(blocks[0].ordered, true);
  assert.deepEqual(blocks[1], { kind: 'code', text: 'zero --version' });
});

test('inline code matches complete delimiter runs and preserves unmatched ticks', () => {
  assert.deepEqual(parseReleaseNoteInlines('use ``path `quoted` end`` or `x`'), [
    { kind: 'text', text: 'use ' },
    { kind: 'code', text: 'path `quoted` end' },
    { kind: 'text', text: ' or ' },
    { kind: 'code', text: 'x' },
  ]);
  const unmatched = `prefix ${'`'.repeat(49_000)} suffix`;
  assert.deepEqual(parseReleaseNoteInlines(unmatched), [{ kind: 'text', text: unmatched }]);
});

test('preview helper respects explicit budgets', () => {
  const blocks = parseReleaseNotes('para one\n\npara two\n\npara three');
  assert.equal(previewReleaseNotes(blocks, 1000, 2).length, 2);
});
