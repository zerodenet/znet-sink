// Limited, text-only reading of GitHub release notes for the mobile v2 card.
//
// Release bodies are remote, untrusted Markdown. This module never produces
// HTML: it turns the source into plain-text blocks and inline spans that the
// Svelte template renders through normal (escaped) text interpolation. Raw
// HTML tags and comments are dropped, images collapse to their alt text, and
// link targets are discarded (the card keeps its own project-owned link to the
// full release page), so nothing remote is fetched or executed.

export type ReleaseNoteInline =
  | { kind: 'text'; text: string }
  | { kind: 'strong'; text: string }
  | { kind: 'code'; text: string };

export interface ReleaseNoteListItem {
  depth: 0 | 1;
  inlines: ReleaseNoteInline[];
}

export type ReleaseNoteBlock =
  | { kind: 'heading'; level: 1 | 2 | 3; inlines: ReleaseNoteInline[] }
  | { kind: 'paragraph'; inlines: ReleaseNoteInline[] }
  | { kind: 'list'; ordered: boolean; items: ReleaseNoteListItem[] }
  | { kind: 'code'; text: string };

export interface ReleaseNotesView {
  /** Every readable block, in source order. */
  blocks: ReleaseNoteBlock[];
  /** Leading whole blocks / whole list items that fit the preview budget. */
  preview: ReleaseNoteBlock[];
  /** True when `preview` omits something from `blocks`. */
  hasMore: boolean;
}

/** Visible characters the collapsed preview aims for before it stops adding blocks. */
export const RELEASE_NOTES_PREVIEW_CHARS = 280;
/** Upper bound on preview rows (paragraphs, headings and list items each count as one). */
export const RELEASE_NOTES_PREVIEW_ROWS = 6;

const FENCE = /^\s{0,3}(`{3,}|~{3,})/;
const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const BULLET = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const RULE = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;
const TABLE_DIVIDER = /^\s*\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)*\|?\s*$/;
const HTML_ONLY = /^\s*<\/?[A-Za-z][^>]*>\s*$/;

function stripHtml(source: string): string {
  return source
    .replace(/<!--[\s\S]*?(-->|$)/g, '')
    .replace(/<(script|style)\b[^>]*>[\s\S]*?(<\/\1\s*>|$)/gi, '')
    .replace(/<\/?[A-Za-z][A-Za-z0-9-]*(\s[^<>]*)?\/?>/g, '');
}

// A code span closes on the next complete run with the same number of ticks.
// Index runs once so long unmatched delimiters do not trigger backtracking.
function* splitCodeSpans(source: string): Generator<{ code: boolean; text: string }> {
  const runs = Array.from(source.matchAll(/`+/g), (run) => ({ index: run.index, length: run[0].length, close: -1 }));
  const nextByLength = new Map<number, number>();
  for (let i = runs.length - 1; i >= 0; i -= 1) {
    const run = runs[i];
    run.close = nextByLength.get(run.length) ?? -1;
    nextByLength.set(run.length, i);
  }
  let start = 0;
  for (let i = 0; i < runs.length; i += 1) {
    const run = runs[i];
    if (run.close < 0) continue;
    const end = runs[run.close];
    yield { code: false, text: source.slice(start, run.index) };
    yield { code: true, text: source.slice(run.index + run.length, end.index) };
    start = end.index + end.length;
    i = run.close;
  }
  if (start < source.length) yield { code: false, text: source.slice(start) };
}

/** Parse inline Markdown into text / strong / code spans. Link targets are dropped. */
export function parseReleaseNoteInlines(source: string): ReleaseNoteInline[] {
  const out: ReleaseNoteInline[] = [];
  const push = (kind: ReleaseNoteInline['kind'], text: string) => {
    if (!text) return;
    const last = out[out.length - 1];
    if (last && last.kind === kind && kind !== 'code') {
      last.text += text;
      return;
    }
    out.push({ kind, text } as ReleaseNoteInline);
  };

  // Code spans first so their contents stay literal.
  for (const part of splitCodeSpans(source)) {
    if (part.code) {
      push('code', part.text.trim());
      continue;
    }
    const text = stripHtml(part.text)
      .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
      .replace(/\[([^\]]+)\]\[[^\]]*\]/g, '$1')
      .replace(/<(https?:\/\/[^>\s]+)>/g, '$1')
      .replace(/\\([\\`*_{}[\]()#+\-.!|>~])/g, '$1');
    const strongParts = text.split(/(\*\*|__)(?=\S)([\s\S]*?\S)\1/);
    for (let j = 0; j < strongParts.length; j += 1) {
      if (j % 3 === 1) continue;
      const kind = j % 3 === 2 ? 'strong' : 'text';
      push(kind, strongParts[j].replace(/(^|[\s(])[*_](?=\S)([^*_]*?\S)[*_](?=$|[\s).,:;!?])/g, '$1$2').replace(/~~(.+?)~~/g, '$1'));
    }
  }
  // Collapse whitespace inside spans and trim the outer edges.
  for (const span of out) {
    if (span.kind !== 'code') span.text = span.text.replace(/\s+/g, ' ');
  }
  if (out.length && out[0].kind !== 'code') out[0].text = out[0].text.replace(/^\s+/, '');
  const tail = out[out.length - 1];
  if (tail && tail.kind !== 'code') tail.text = tail.text.replace(/\s+$/, '');
  return out.filter((span) => span.text.length > 0);
}

export function releaseNoteInlineText(inlines: ReleaseNoteInline[]): string {
  return inlines.map((span) => span.text).join('');
}

function tableCells(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim());
}

/** Parse release-note Markdown into readable blocks. */
export function parseReleaseNotes(source: string | null | undefined): ReleaseNoteBlock[] {
  if (!source) return [];
  const lines = source
    .replace(/\r\n?/g, '\n')
    .replace(/<!--[\s\S]*?(-->|$)/g, '')
    .replace(/<(script|style)\b[^>]*>[\s\S]*?(<\/\1\s*>|$)/gi, '')
    .split('\n');
  const blocks: ReleaseNoteBlock[] = [];
  let paragraph: string[] = [];
  let list: { ordered: boolean; items: { indent: number; text: string[] }[] } | null = null;

  const flushParagraph = () => {
    if (!paragraph.length) return;
    const inlines = parseReleaseNoteInlines(paragraph.join(' '));
    if (inlines.length) blocks.push({ kind: 'paragraph', inlines });
    paragraph = [];
  };
  const flushList = () => {
    if (!list) return;
    const baseIndent = Math.min(...list.items.map((item) => item.indent));
    const items: ReleaseNoteListItem[] = [];
    for (const item of list.items) {
      const inlines = parseReleaseNoteInlines(item.text.join(' '));
      if (inlines.length) items.push({ depth: item.indent - baseIndent >= 2 ? 1 : 0, inlines });
    }
    if (items.length) blocks.push({ kind: 'list', ordered: list.ordered, items });
    list = null;
  };
  const flushAll = () => {
    flushParagraph();
    flushList();
  };

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];

    const fence = line.match(FENCE);
    if (fence) {
      flushAll();
      const marker = fence[1];
      const body: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trimStart().startsWith(marker)) {
        body.push(lines[i]);
        i += 1;
      }
      const text = body.join('\n').replace(/^\n+|\s+$/g, '');
      if (text) blocks.push({ kind: 'code', text });
      continue;
    }

    if (!line.trim()) {
      flushParagraph();
      // A blank line inside a list only ends it if the next content is not another item.
      if (list) {
        let next = i + 1;
        while (next < lines.length && !lines[next].trim()) next += 1;
        if (next >= lines.length || !BULLET.test(lines[next])) flushList();
      }
      continue;
    }

    if (HTML_ONLY.test(line) || RULE.test(line)) {
      flushAll();
      continue;
    }

    const heading = line.match(HEADING);
    if (heading) {
      flushAll();
      const inlines = parseReleaseNoteInlines(heading[2]);
      if (inlines.length) {
        const level = Math.min(heading[1].length, 3) as 1 | 2 | 3;
        blocks.push({ kind: 'heading', level, inlines });
      }
      continue;
    }

    if (line.includes('|') && i + 1 < lines.length && TABLE_DIVIDER.test(lines[i + 1]) && lines[i + 1].includes('-')) {
      flushAll();
      i += 2;
      const items: ReleaseNoteListItem[] = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
        const text = tableCells(lines[i]).filter(Boolean).join(' · ');
        const inlines = parseReleaseNoteInlines(text);
        if (inlines.length) items.push({ depth: 0, inlines });
        i += 1;
      }
      i -= 1;
      if (items.length) blocks.push({ kind: 'list', ordered: false, items });
      continue;
    }

    const bullet = line.match(BULLET);
    if (bullet && !(paragraph.length && /^\d/.test(bullet[2]) && !list)) {
      flushParagraph();
      const ordered = /^\d/.test(bullet[2]);
      if (list && list.ordered !== ordered && bullet[1].length === 0) flushList();
      if (!list) list = { ordered, items: [] };
      list.items.push({ indent: bullet[1].replace(/\t/g, '    ').length, text: [bullet[3]] });
      continue;
    }

    const quoteless = line.replace(/^\s{0,3}>\s?/, '');
    if (list && /^\s+\S/.test(line) && !paragraph.length) {
      list.items[list.items.length - 1].text.push(quoteless.trim());
      continue;
    }
    flushList();
    paragraph.push(quoteless.trim());
  }
  flushAll();
  return blocks;
}

function normalizeVersion(value: string): string {
  return value.trim().toLowerCase().replace(/^v(?=\d)/, '');
}

/**
 * Drop a leading heading that only restates the release the card already shows
 * (for example `# ZNet Sink v0.0.1` or `## 0.0.2-rc.202611170914`).
 */
export function dropRedundantTitle(blocks: ReleaseNoteBlock[], version: string | null | undefined): ReleaseNoteBlock[] {
  const first = blocks[0];
  const normalized = version ? normalizeVersion(version) : '';
  if (!first || first.kind !== 'heading' || !normalized) return blocks;
  const text = releaseNoteInlineText(first.inlines).toLowerCase();
  const mentionsVersion = text.split(/[\s()[\],:]+/).some((word) => normalizeVersion(word) === normalized);
  return mentionsVersion ? blocks.slice(1) : blocks;
}

function blockLength(block: ReleaseNoteBlock): number {
  if (block.kind === 'code') return block.text.length;
  if (block.kind === 'list') return block.items.reduce((sum, item) => sum + releaseNoteInlineText(item.inlines).length, 0);
  return releaseNoteInlineText(block.inlines).length;
}

/**
 * Collect leading whole blocks for the collapsed card. Paragraphs and list
 * items are never cut mid-way; a heading is never left dangling at the end.
 */
export function previewReleaseNotes(
  blocks: ReleaseNoteBlock[],
  maxChars = RELEASE_NOTES_PREVIEW_CHARS,
  maxRows = RELEASE_NOTES_PREVIEW_ROWS,
): ReleaseNoteBlock[] {
  const preview: ReleaseNoteBlock[] = [];
  let chars = 0;
  let rows = 0;
  const hasContent = () => preview.some((block) => block.kind !== 'heading');

  for (const block of blocks) {
    if (block.kind === 'list') {
      const items: ReleaseNoteListItem[] = [];
      for (const item of block.items) {
        const length = releaseNoteInlineText(item.inlines).length;
        const fits = chars + length <= maxChars && rows + 1 <= maxRows;
        if (!fits && (hasContent() || items.length)) break;
        items.push(item);
        chars += length;
        rows += 1;
      }
      if (items.length) preview.push({ ...block, items });
      if (items.length < block.items.length) break;
      continue;
    }
    const length = blockLength(block);
    const fits = chars + length <= maxChars && rows + 1 <= maxRows;
    if (!fits && hasContent()) break;
    preview.push(block);
    chars += length;
    rows += 1;
    if (!fits) break;
  }
  while (preview.length && preview[preview.length - 1].kind === 'heading') preview.pop();
  return preview;
}

function sameRows(a: ReleaseNoteBlock[], b: ReleaseNoteBlock[]): boolean {
  const count = (blocks: ReleaseNoteBlock[]) =>
    blocks.reduce((sum, block) => sum + (block.kind === 'list' ? block.items.length : 1), 0);
  return count(a) === count(b);
}

export function buildReleaseNotesView(
  source: string | null | undefined,
  version: string | null | undefined,
): ReleaseNotesView {
  const blocks = dropRedundantTitle(parseReleaseNotes(source), version);
  const preview = previewReleaseNotes(blocks);
  return { blocks, preview, hasMore: !sameRows(preview, blocks) };
}
