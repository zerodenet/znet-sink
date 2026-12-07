//! Advanced subscription and local-import processing engine.
//!
//! Covers:
//! 1. Bounded Thompson-NFA `node_filter` (ReDoS-proof) with group & route integrity cleanup.
//! 2. Strict `website_url` validation (HTTP/HTTPS only, no embedded credentials).
//! 3. Authenticated decryption (`AES-256-GCM` / `ChaCha20-Poly1305` + `PBKDF2-HMAC-SHA256` / `SHA-256`).
//! 4. Privacy-first anonymous device headers (`x-hwid`, `x-device-os`, `x-ver-os`, `x-device-model`).
//! 5. Stripping imported routing rules & rule-sets when `preserve_rules == Some(false)`.
//! 6. Safe failed-node pruning after post-update latency probes (with 0-node guard).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::num::NonZeroU32;
use std::path::Path;

use base64::{engine::general_purpose, Engine as _};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, CHACHA20_POLY1305, NONCE_LEN};
use ring::pbkdf2;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::errors::{AppError, AppResult};

const MAX_FILTER_BYTES: usize = 4096;
const MAX_FILTER_CLAUSES: usize = 64;
const MAX_CLAUSE_BRANCHES: usize = 64;
const MAX_PATTERN_CHARS: usize = 256;
const MAX_WEBSITE_URL_LEN: usize = 2048;
pub(crate) const MAX_SITE_ICON_BYTES: usize = 64 * 1024;

const MAX_ENCRYPTED_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;
const MIN_PBKDF2_ITERATIONS: u32 = 1;
const DEFAULT_PBKDF2_ITERATIONS: u32 = 100_000;
const MAX_PBKDF2_ITERATIONS: u32 = 600_000;
const MIN_SALT_BYTES: usize = 8;
const MAX_SALT_BYTES: usize = 64;
const COMPACT_ENVELOPE_PREFIX: &str = "znet-enc:v1:";
const ANONYMOUS_SEED_FILE: &str = "anonymous-device-seed.bin";

const DECRYPT_FAILURE_MESSAGE: &str =
    "订阅内容解密失败：密码错误或加密格式不受支持，已保留旧材料";
const FILTER_EMPTY_MATCH_MESSAGE: &str = "节点过滤规则未匹配到任何节点，已保留旧材料";

// ── ① Bounded anti-ReDoS node filter ─────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtomKind {
    Any,
    Lit(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quantifier {
    One,
    Opt,
    ZeroOrMore,
    OneOrMore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PatternAtom {
    kind: AtomKind,
    quant: Quantifier,
}

impl PatternAtom {
    fn matches(&self, ch: char) -> bool {
        match self.kind {
            AtomKind::Any => true,
            AtomKind::Lit(expected) => expected == ch,
        }
    }
}

#[derive(Clone, Debug)]
struct CompiledPattern {
    anchored_start: bool,
    anchored_end: bool,
    atoms: Vec<PatternAtom>,
}

impl CompiledPattern {
    fn compile(raw: &str) -> AppResult<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid_argument("节点过滤规则包含空的匹配模式"));
        }
        let chars: Vec<char> = trimmed.to_lowercase().chars().collect();
        if chars.len() > MAX_PATTERN_CHARS {
            return Err(AppError::invalid_argument(format!(
                "单条节点过滤模式长度不能超过 {MAX_PATTERN_CHARS} 个字符"
            )));
        }

        let mut start = 0usize;
        let mut end = chars.len();
        let mut anchored_start = false;
        let mut anchored_end = false;

        if chars.first() == Some(&'^') {
            anchored_start = true;
            start = 1;
        }
        if end > start && chars[end - 1] == '$' {
            // Check whether the trailing `$` is escaped by an odd number of `\`.
            let mut backslashes = 0usize;
            let mut idx = end - 1;
            while idx > start && chars[idx - 1] == '\\' {
                backslashes += 1;
                idx -= 1;
            }
            if backslashes % 2 == 0 {
                anchored_end = true;
                end -= 1;
            }
        }

        let slice = &chars[start..end];
        let mut atoms = Vec::with_capacity(slice.len());
        let mut i = 0usize;
        while i < slice.len() {
            let kind = match slice[i] {
                '\\' => {
                    if i + 1 < slice.len() {
                        i += 1;
                        AtomKind::Lit(slice[i])
                    } else {
                        AtomKind::Lit('\\')
                    }
                }
                '.' => AtomKind::Any,
                other => AtomKind::Lit(other),
            };
            i += 1;

            let quant = if i < slice.len() {
                match slice[i] {
                    '*' => {
                        i += 1;
                        Quantifier::ZeroOrMore
                    }
                    '+' => {
                        i += 1;
                        Quantifier::OneOrMore
                    }
                    '?' => {
                        i += 1;
                        Quantifier::Opt
                    }
                    _ => Quantifier::One,
                }
            } else {
                Quantifier::One
            };

            atoms.push(PatternAtom { kind, quant });
        }

        Ok(Self {
            anchored_start,
            anchored_end,
            atoms,
        })
    }

    fn epsilon_closure(&self, states: &mut [bool]) {
        for (idx, atom) in self.atoms.iter().enumerate() {
            if states[idx] && matches!(atom.quant, Quantifier::Opt | Quantifier::ZeroOrMore) {
                states[idx + 1] = true;
            }
        }
    }

    /// Strictly `O(atoms.len() * text.chars().count())` Thompson NFA DP matcher.
    /// Zero backtracking -> provably immune to catastrophic ReDoS.
    fn matches(&self, haystack_lower: &[char]) -> bool {
        let m = self.atoms.len();
        let mut states = vec![false; m + 1];
        states[0] = true;
        self.epsilon_closure(&mut states);

        if !self.anchored_end && states[m] {
            return true;
        }

        let mut next = vec![false; m + 1];
        for &ch in haystack_lower {
            if !self.anchored_start {
                states[0] = true;
                self.epsilon_closure(&mut states);
            }

            next.fill(false);
            for (i, atom) in self.atoms.iter().enumerate() {
                if states[i] && atom.matches(ch) {
                    match atom.quant {
                        Quantifier::One | Quantifier::Opt => {
                            next[i + 1] = true;
                        }
                        Quantifier::ZeroOrMore | Quantifier::OneOrMore => {
                            next[i] = true;
                            next[i + 1] = true;
                        }
                    }
                }
            }

            self.epsilon_closure(&mut next);
            std::mem::swap(&mut states, &mut next);

            if !self.anchored_end && states[m] {
                return true;
            }
        }

        states[m]
    }
}

#[derive(Clone, Debug)]
struct FilterClause {
    negated: bool,
    branches: Vec<CompiledPattern>,
}

impl FilterClause {
    fn matches(&self, haystack_lower: &[char]) -> bool {
        let matched = self
            .branches
            .iter()
            .any(|pattern| pattern.matches(haystack_lower));
        if self.negated {
            !matched
        } else {
            matched
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledNodeFilter {
    clauses: Vec<FilterClause>,
}

impl CompiledNodeFilter {
    pub(crate) fn compile(raw: &str) -> AppResult<Self> {
        if raw.len() > MAX_FILTER_BYTES {
            return Err(AppError::invalid_argument(format!(
                "节点过滤规则过长（上限 {MAX_FILTER_BYTES} 字节）"
            )));
        }

        let mut clauses = Vec::new();
        for raw_clause in raw.split([',', '\n', '\r']) {
            let trimmed = raw_clause.trim();
            if trimmed.is_empty() {
                continue;
            }
            if clauses.len() >= MAX_FILTER_CLAUSES {
                return Err(AppError::invalid_argument(format!(
                    "节点过滤规则子句过多（上限 {MAX_FILTER_CLAUSES} 条）"
                )));
            }
            let (negated, body) = match trimmed.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, trimmed),
            };
            if body.is_empty() {
                return Err(AppError::invalid_argument("排除子句 `!` 后不能为空"));
            }

            let mut branches = Vec::new();
            for raw_branch in body.split('|') {
                let branch = raw_branch.trim();
                if branch.is_empty() {
                    return Err(AppError::invalid_argument("节点过滤规则中 `|` 两侧不能为空"));
                }
                if branches.len() >= MAX_CLAUSE_BRANCHES {
                    return Err(AppError::invalid_argument(format!(
                        "单条过滤子句的 `|` 分支过多（上限 {MAX_CLAUSE_BRANCHES} 个）"
                    )));
                }
                branches.push(CompiledPattern::compile(branch)?);
            }
            clauses.push(FilterClause { negated, branches });
        }

        Ok(Self { clauses })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    pub(crate) fn matches_tag(&self, tag: &str) -> bool {
        if self.clauses.is_empty() {
            return true;
        }
        let lower: Vec<char> = tag.to_lowercase().chars().collect();
        self.clauses.iter().all(|clause| clause.matches(&lower))
    }
}

/// Validate a user-supplied `node_filter` string without executing it on nodes.
pub(crate) fn validate_node_filter(raw: &str) -> AppResult<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let _ = CompiledNodeFilter::compile(trimmed)?;
    Ok(Some(trimmed.to_string()))
}

// ── ①b Bounded Thompson-NFA Clash regex (`proxy-providers` / `proxy-groups` filter) ──

const MAX_CLASH_REGEX_BYTES: usize = 2048;
const MAX_CLASH_REGEX_STATES: usize = 1024;
const MAX_CLASH_REGEX_DEPTH: usize = 16;
const MAX_CLASH_REGEX_QUANTIFIER_REPEAT: usize = 32;
pub(crate) const MAX_CLASH_REGEX_INPUT_CHARS: usize = 512;
pub(crate) const MAX_CLASH_REGEX_STEPS_PER_GROUP: usize = 10_000_000;
pub(crate) const MAX_CLASH_REGEX_STEPS_TOTAL: usize = 50_000_000;
pub(crate) const MAX_CLASH_GROUP_EXPANSION: usize = 16_384;
pub(crate) const MAX_CLASH_TOTAL_GROUP_EXPANSIONS: usize = 131_072;

#[derive(Clone, Debug)]
enum CharMatcher {
    Any,
    Literal { ch: char, case_insensitive: bool },
    Class {
        negated: bool,
        case_insensitive: bool,
        items: Vec<ClassItem>,
    },
}

#[derive(Clone, Debug)]
enum ClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

impl ClassItem {
    fn matches(&self, ch: char, case_insensitive: bool) -> bool {
        match *self {
            Self::Single(expected) => char_eq(ch, expected, case_insensitive),
            Self::Range(start, end) => {
                if !case_insensitive {
                    ch >= start && ch <= end
                } else {
                    let c_low = fold_char(ch);
                    let s_low = fold_char(start);
                    let e_low = fold_char(end);
                    (ch >= start && ch <= end) || (c_low >= s_low && c_low <= e_low)
                }
            }
            Self::Digit => ch.is_ascii_digit(),
            Self::NonDigit => !ch.is_ascii_digit(),
            Self::Word => ch.is_ascii_alphanumeric() || ch == '_',
            Self::NonWord => !(ch.is_ascii_alphanumeric() || ch == '_'),
            Self::Space => ch.is_whitespace(),
            Self::NonSpace => !ch.is_whitespace(),
        }
    }
}

fn fold_char(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

fn char_eq(a: char, b: char, case_insensitive: bool) -> bool {
    if case_insensitive {
        a == b || fold_char(a) == fold_char(b)
    } else {
        a == b
    }
}

impl CharMatcher {
    fn matches(&self, ch: char) -> bool {
        match self {
            Self::Any => ch != '\n',
            Self::Literal {
                ch: expected,
                case_insensitive,
            } => char_eq(ch, *expected, *case_insensitive),
            Self::Class {
                negated,
                case_insensitive,
                items,
            } => {
                let matched = items
                    .iter()
                    .any(|item| item.matches(ch, *case_insensitive));
                if *negated {
                    !matched
                } else {
                    matched
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum NfaState {
    Match,
    Char { matcher: CharMatcher, next: usize },
    Split { a: usize, b: usize },
    Jump { next: usize },
    StartAnchor { next: usize },
    EndAnchor { next: usize },
}

#[derive(Clone, Copy, Debug)]
struct NfaFragment {
    start: usize,
    end: usize,
}

/// Provably linear-time `O(states * chars)` bounded Thompson-NFA regex for
/// Clash `proxy-providers` / `proxy-groups` `filter` and `exclude-filter`.
#[derive(Clone, Debug)]
pub(crate) struct ClashRegex {
    states: Vec<NfaState>,
    start: usize,
}

impl ClashRegex {
    pub(crate) fn compile(pattern: &str) -> AppResult<Self> {
        if pattern.len() > MAX_CLASH_REGEX_BYTES {
            return Err(AppError::invalid_argument(format!(
                "Clash 过滤正则过长（上限 {MAX_CLASH_REGEX_BYTES} 字节）"
            )));
        }
        let chars: Vec<char> = pattern.chars().collect();
        let mut compiler = ClashRegexCompiler {
            chars: &chars,
            pos: 0,
            states: Vec::new(),
            depth: 0,
            case_insensitive: false,
        };
        let fragment = compiler.parse_alternation()?;
        if compiler.pos != chars.len() {
            return Err(AppError::invalid_argument(
                "Clash 过滤正则存在未匹配的括号或非法尾部字符",
            ));
        }
        let accept = compiler.push_state(NfaState::Match)?;
        compiler.patch_end(fragment.end, accept);
        Ok(Self {
            states: compiler.states,
            start: fragment.start,
        })
    }

    pub(crate) fn is_match(&self, text: &str) -> bool {
        let mut budget = MAX_CLASH_REGEX_STEPS_PER_GROUP;
        self.is_match_with_budget(text, &mut budget)
            .unwrap_or(false)
    }

    pub(crate) fn is_match_with_budget(
        &self,
        text: &str,
        remaining_steps: &mut usize,
    ) -> AppResult<bool> {
        let chars: Vec<char> = text.chars().collect();
        let len = chars.len();
        if len > MAX_CLASH_REGEX_INPUT_CHARS {
            return Err(AppError::invalid_argument(format!(
                "节点名称长度超出正则匹配安全上限（上限 {MAX_CLASH_REGEX_INPUT_CHARS} 字符）"
            )));
        }
        let n = self.states.len();
        let step_cost = n.max(1);
        let charge = |remaining: &mut usize| -> AppResult<()> {
            if *remaining < step_cost {
                return Err(AppError::invalid_argument(
                    "Clash 过滤正则匹配计算量超出安全上限，已拒绝此次订阅更新",
                ));
            }
            *remaining -= step_cost;
            Ok(())
        };
        charge(remaining_steps)?;

        let mut current = vec![false; n];
        let mut next = vec![false; n];
        let mut stack = Vec::with_capacity(n.min(64));

        self.add_epsilon_closure(&mut current, self.start, 0, len, &mut stack);
        if self.has_match(&current) {
            return Ok(true);
        }

        for (idx, &ch) in chars.iter().enumerate() {
            charge(remaining_steps)?;
            next.fill(false);
            let next_pos = idx + 1;
            for (state_id, &active) in current.iter().enumerate() {
                if !active {
                    continue;
                }
                if let NfaState::Char { matcher, next: target } = &self.states[state_id] {
                    if matcher.matches(ch) {
                        self.add_epsilon_closure(&mut next, *target, next_pos, len, &mut stack);
                    }
                }
            }
            // Unanchored substring search: allow a fresh match starting at `next_pos`.
            self.add_epsilon_closure(&mut next, self.start, next_pos, len, &mut stack);
            std::mem::swap(&mut current, &mut next);
            if self.has_match(&current) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn has_match(&self, active: &[bool]) -> bool {
        active
            .iter()
            .enumerate()
            .any(|(id, &on)| on && matches!(self.states[id], NfaState::Match))
    }

    fn add_epsilon_closure(
        &self,
        active: &mut [bool],
        entry: usize,
        pos: usize,
        len: usize,
        stack: &mut Vec<usize>,
    ) {
        stack.clear();
        stack.push(entry);
        while let Some(id) = stack.pop() {
            if active[id] {
                continue;
            }
            active[id] = true;
            match self.states[id] {
                NfaState::Jump { next } => stack.push(next),
                NfaState::Split { a, b } => {
                    stack.push(a);
                    stack.push(b);
                }
                NfaState::StartAnchor { next } => {
                    if pos == 0 {
                        stack.push(next);
                    }
                }
                NfaState::EndAnchor { next } => {
                    if pos == len {
                        stack.push(next);
                    }
                }
                NfaState::Match | NfaState::Char { .. } => {}
            }
        }
    }
}

struct ClashRegexCompiler<'a> {
    chars: &'a [char],
    pos: usize,
    states: Vec<NfaState>,
    depth: usize,
    case_insensitive: bool,
}

impl<'a> ClashRegexCompiler<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn push_state(&mut self, state: NfaState) -> AppResult<usize> {
        if self.states.len() >= MAX_CLASH_REGEX_STATES {
            return Err(AppError::invalid_argument(format!(
                "Clash 过滤正则状态数超出上限（上限 {MAX_CLASH_REGEX_STATES}）"
            )));
        }
        let id = self.states.len();
        self.states.push(state);
        Ok(id)
    }

    fn patch_end(&mut self, end_jump: usize, target: usize) {
        self.states[end_jump] = NfaState::Jump { next: target };
    }

    fn empty_fragment(&mut self) -> AppResult<NfaFragment> {
        let placeholder = self.push_state(NfaState::Jump { next: 0 })?;
        Ok(NfaFragment {
            start: placeholder,
            end: placeholder,
        })
    }

    fn concat_fragments(&mut self, first: NfaFragment, second: NfaFragment) -> NfaFragment {
        self.patch_end(first.end, second.start);
        NfaFragment {
            start: first.start,
            end: second.end,
        }
    }

    fn parse_alternation(&mut self) -> AppResult<NfaFragment> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            return Ok(branches.remove(0));
        }
        let end = self.push_state(NfaState::Jump { next: 0 })?;
        let mut iter = branches.into_iter().rev();
        let last = iter.next().unwrap();
        self.patch_end(last.end, end);
        let mut acc_start = last.start;
        for branch in iter {
            self.patch_end(branch.end, end);
            acc_start = self.push_state(NfaState::Split {
                a: branch.start,
                b: acc_start,
            })?;
        }
        Ok(NfaFragment {
            start: acc_start,
            end,
        })
    }

    fn parse_concat(&mut self) -> AppResult<NfaFragment> {
        let mut current: Option<NfaFragment> = None;
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            if let Some(atom) = self.parse_quantified()? {
                current = Some(match current {
                    Some(prev) => self.concat_fragments(prev, atom),
                    None => atom,
                });
            }
        }
        match current {
            Some(frag) => Ok(frag),
            None => self.empty_fragment(),
        }
    }

    fn clone_fragment(
        &mut self,
        orig: NfaFragment,
        state_start: usize,
        state_end: usize,
    ) -> AppResult<NfaFragment> {
        let count = state_end.saturating_sub(state_start);
        let new_base = self.states.len();
        if new_base.saturating_add(count) > MAX_CLASH_REGEX_STATES {
            return Err(AppError::invalid_argument(format!(
                "Clash 过滤正则状态数超出上限（上限 {MAX_CLASH_REGEX_STATES}）"
            )));
        }
        let remap = |idx: usize| idx - state_start + new_base;
        let snapshot: Vec<NfaState> = self.states[state_start..state_end].to_vec();
        for (offset, state) in snapshot.into_iter().enumerate() {
            let orig_idx = state_start + offset;
            let cloned = if orig_idx == orig.end {
                NfaState::Jump { next: 0 }
            } else {
                match state {
                    NfaState::Match => NfaState::Match,
                    NfaState::Char { matcher, next } => NfaState::Char {
                        matcher,
                        next: remap(next),
                    },
                    NfaState::Split { a, b } => NfaState::Split {
                        a: remap(a),
                        b: remap(b),
                    },
                    NfaState::Jump { next } => NfaState::Jump { next: remap(next) },
                    NfaState::StartAnchor { next } => NfaState::StartAnchor { next: remap(next) },
                    NfaState::EndAnchor { next } => NfaState::EndAnchor { next: remap(next) },
                }
            };
            self.push_state(cloned)?;
        }
        Ok(NfaFragment {
            start: remap(orig.start),
            end: remap(orig.end),
        })
    }

    fn parse_bounded_quantifier(&mut self) -> AppResult<(usize, Option<usize>)> {
        // Consume '{'
        self.pos += 1;
        let min_start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == min_start {
            return Err(AppError::invalid_argument(
                "Clash 过滤正则包含不支持或无效的 `{m,n}` 量词语法",
            ));
        }
        let min_str: String = self.chars[min_start..self.pos].iter().collect();
        let min = min_str.parse::<usize>().map_err(|_| {
            AppError::invalid_argument("Clash 过滤正则 `{m,n}` 重复次数超出安全上限")
        })?;
        if min > MAX_CLASH_REGEX_QUANTIFIER_REPEAT {
            return Err(AppError::invalid_argument(format!(
                "Clash 过滤正则 `{{m,n}}` 重复次数超出安全上限（上限 {MAX_CLASH_REGEX_QUANTIFIER_REPEAT}）"
            )));
        }
        let max = match self.peek() {
            Some('}') => {
                self.pos += 1;
                Some(min)
            }
            Some(',') => {
                self.pos += 1;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    None
                } else {
                    let max_start = self.pos;
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.pos += 1;
                    }
                    if self.pos == max_start || self.peek() != Some('}') {
                        return Err(AppError::invalid_argument(
                            "Clash 过滤正则包含不支持或无效的 `{m,n}` 量词语法",
                        ));
                    }
                    let max_str: String = self.chars[max_start..self.pos].iter().collect();
                    let max_val = max_str.parse::<usize>().map_err(|_| {
                        AppError::invalid_argument("Clash 过滤正则 `{m,n}` 重复次数超出安全上限")
                    })?;
                    self.pos += 1; // consume '}'
                    if max_val < min || max_val > MAX_CLASH_REGEX_QUANTIFIER_REPEAT {
                        return Err(AppError::invalid_argument(format!(
                            "Clash 过滤正则 `{{m,n}}` 范围无效或超出安全上限（上限 {MAX_CLASH_REGEX_QUANTIFIER_REPEAT}）"
                        )));
                    }
                    Some(max_val)
                }
            }
            _ => {
                return Err(AppError::invalid_argument(
                    "Clash 过滤正则包含未闭合或无效的 `{m,n}` 量词",
                ));
            }
        };
        if self.peek() == Some('?') {
            self.pos += 1;
        }
        Ok((min, max))
    }

    fn parse_quantified(&mut self) -> AppResult<Option<NfaFragment>> {
        let mut frag_state_start = self.states.len();
        let Some(atom) = self.parse_atom()? else {
            return Ok(None);
        };
        let mut frag = atom;
        while let Some(q) = self.peek() {
            match q {
                '*' => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        self.pos += 1;
                    }
                    let end = self.push_state(NfaState::Jump { next: 0 })?;
                    let split = self.push_state(NfaState::Split {
                        a: frag.start,
                        b: end,
                    })?;
                    self.patch_end(frag.end, split);
                    frag = NfaFragment { start: split, end };
                }
                '+' => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        self.pos += 1;
                    }
                    let end = self.push_state(NfaState::Jump { next: 0 })?;
                    let split = self.push_state(NfaState::Split {
                        a: frag.start,
                        b: end,
                    })?;
                    self.patch_end(frag.end, split);
                    frag = NfaFragment {
                        start: frag.start,
                        end,
                    };
                }
                '?' => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        self.pos += 1;
                    }
                    let end = self.push_state(NfaState::Jump { next: 0 })?;
                    let split = self.push_state(NfaState::Split {
                        a: frag.start,
                        b: end,
                    })?;
                    self.patch_end(frag.end, end);
                    frag = NfaFragment { start: split, end };
                }
                '{' => {
                    let (min, max) = self.parse_bounded_quantifier()?;
                    let frag_state_end = self.states.len();
                    let next_frag_state_start = self.states.len();
                    let mut combined: Option<NfaFragment> = None;
                    for _ in 0..min {
                        let copy = self.clone_fragment(frag, frag_state_start, frag_state_end)?;
                        combined = Some(match combined {
                            Some(prev) => self.concat_fragments(prev, copy),
                            None => copy,
                        });
                    }
                    match max {
                        Some(max_val) => {
                            for _ in min..max_val {
                                let copy =
                                    self.clone_fragment(frag, frag_state_start, frag_state_end)?;
                                let end = self.push_state(NfaState::Jump { next: 0 })?;
                                let split = self.push_state(NfaState::Split {
                                    a: copy.start,
                                    b: end,
                                })?;
                                self.patch_end(copy.end, end);
                                let opt = NfaFragment { start: split, end };
                                combined = Some(match combined {
                                    Some(prev) => self.concat_fragments(prev, opt),
                                    None => opt,
                                });
                            }
                        }
                        None => {
                            let copy =
                                self.clone_fragment(frag, frag_state_start, frag_state_end)?;
                            let end = self.push_state(NfaState::Jump { next: 0 })?;
                            let split = self.push_state(NfaState::Split {
                                a: copy.start,
                                b: end,
                            })?;
                            self.patch_end(copy.end, split);
                            let star = NfaFragment { start: split, end };
                            combined = Some(match combined {
                                Some(prev) => self.concat_fragments(prev, star),
                                None => star,
                            });
                        }
                    }
                    frag = match combined {
                        Some(f) => f,
                        None => self.empty_fragment()?,
                    };
                    frag_state_start = next_frag_state_start;
                }
                _ => break,
            }
        }
        Ok(Some(frag))
    }

    fn parse_atom(&mut self) -> AppResult<Option<NfaFragment>> {
        let Some(ch) = self.peek() else {
            return Ok(None);
        };
        match ch {
            '*' | '+' | '?' | '{' => Err(AppError::invalid_argument(
                "Clash 过滤正则量词缺少前导原子",
            )),
            '^' => {
                self.pos += 1;
                let end = self.push_state(NfaState::Jump { next: 0 })?;
                let start = self.push_state(NfaState::StartAnchor { next: end })?;
                Ok(Some(NfaFragment { start, end }))
            }
            '$' => {
                self.pos += 1;
                let end = self.push_state(NfaState::Jump { next: 0 })?;
                let start = self.push_state(NfaState::EndAnchor { next: end })?;
                Ok(Some(NfaFragment { start, end }))
            }
            '.' => {
                self.pos += 1;
                self.single_char_fragment(CharMatcher::Any).map(Some)
            }
            '\\' => {
                self.pos += 1;
                let matcher = self.parse_escape_matcher()?;
                self.single_char_fragment(matcher).map(Some)
            }
            '[' => {
                let matcher = self.parse_char_class()?;
                self.single_char_fragment(matcher).map(Some)
            }
            '(' => self.parse_group(),
            other => {
                self.pos += 1;
                self.single_char_fragment(CharMatcher::Literal {
                    ch: other,
                    case_insensitive: self.case_insensitive,
                })
                .map(Some)
            }
        }
    }

    fn parse_group(&mut self) -> AppResult<Option<NfaFragment>> {
        self.pos += 1; // consume '('
        if self.depth >= MAX_CLASH_REGEX_DEPTH {
            return Err(AppError::invalid_argument(
                "Clash 过滤正则括号嵌套层级过深",
            ));
        }
        let saved_ci = self.case_insensitive;
        if self.peek() == Some('?') {
            self.pos += 1;
            match self.peek() {
                Some(':') => {
                    self.pos += 1;
                }
                Some('i') | Some('-') => {
                    let mut next_ci = self.case_insensitive;
                    let mut neg = false;
                    let mut saw_flag = false;
                    while let Some(flag) = self.peek() {
                        match flag {
                            '-' if !neg => {
                                neg = true;
                                self.pos += 1;
                            }
                            'i' => {
                                next_ci = !neg;
                                saw_flag = true;
                                self.pos += 1;
                            }
                            ')' if saw_flag => {
                                self.pos += 1;
                                self.case_insensitive = next_ci;
                                return Ok(None);
                            }
                            ':' if saw_flag => {
                                self.pos += 1;
                                self.case_insensitive = next_ci;
                                break;
                            }
                            _ => {
                                return Err(AppError::invalid_argument(
                                    "Clash 过滤正则包含不支持的分组修饰符",
                                ));
                            }
                        }
                    }
                }
                _ => {
                    return Err(AppError::invalid_argument(
                        "Clash 过滤正则不支持前瞻/后顾等扩展分组语法",
                    ));
                }
            }
        }
        self.depth += 1;
        let inner = self.parse_alternation()?;
        self.depth -= 1;
        self.case_insensitive = saved_ci;
        if self.peek() != Some(')') {
            return Err(AppError::invalid_argument(
                "Clash 过滤正则存在未闭合的 `(`",
            ));
        }
        self.pos += 1;
        Ok(Some(inner))
    }

    fn parse_escape_matcher(&mut self) -> AppResult<CharMatcher> {
        let Some(escaped) = self.peek() else {
            return Err(AppError::invalid_argument(
                "Clash 过滤正则以孤立的反斜杠结尾",
            ));
        };
        self.pos += 1;
        let ci = self.case_insensitive;
        let item = match escaped {
            'd' => Some(ClassItem::Digit),
            'D' => Some(ClassItem::NonDigit),
            'w' => Some(ClassItem::Word),
            'W' => Some(ClassItem::NonWord),
            's' => Some(ClassItem::Space),
            'S' => Some(ClassItem::NonSpace),
            '1'..='9' => {
                return Err(AppError::invalid_argument(
                    "Clash 过滤正则不支持反向引用",
                ));
            }
            'b' | 'B' | 'p' | 'P' | 'k' | 'A' | 'z' | 'Z' | 'G' => {
                return Err(AppError::invalid_argument(format!(
                    "Clash 过滤正则不支持扩展转义语法 `\\{escaped}`"
                )));
            }
            _ => None,
        };
        if let Some(item) = item {
            Ok(CharMatcher::Class {
                negated: false,
                case_insensitive: ci,
                items: vec![item],
            })
        } else {
            Ok(CharMatcher::Literal {
                ch: escaped,
                case_insensitive: ci,
            })
        }
    }

    fn parse_char_class(&mut self) -> AppResult<CharMatcher> {
        self.pos += 1; // consume '['
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        while let Some(ch) = self.peek() {
            if ch == ']' && !first {
                self.pos += 1;
                return Ok(CharMatcher::Class {
                    negated,
                    case_insensitive: self.case_insensitive,
                    items,
                });
            }
            first = false;
            if ch == '\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(AppError::invalid_argument("Clash 过滤正则字符集未闭合"));
                };
                self.pos += 1;
                match esc {
                    'd' => items.push(ClassItem::Digit),
                    'D' => items.push(ClassItem::NonDigit),
                    'w' => items.push(ClassItem::Word),
                    'W' => items.push(ClassItem::NonWord),
                    's' => items.push(ClassItem::Space),
                    'S' => items.push(ClassItem::NonSpace),
                    other => items.push(ClassItem::Single(other)),
                }
                continue;
            }
            self.pos += 1;
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&c| c != ']')
            {
                self.pos += 1; // consume '-'
                let end = match self.peek() {
                    Some('\\') => {
                        self.pos += 1;
                        let Some(esc) = self.peek() else {
                            return Err(AppError::invalid_argument("Clash 过滤正则字符集未闭合"));
                        };
                        self.pos += 1;
                        esc
                    }
                    Some(c) => {
                        self.pos += 1;
                        c
                    }
                    None => {
                        return Err(AppError::invalid_argument("Clash 过滤正则字符集未闭合"));
                    }
                };
                if end < ch {
                    return Err(AppError::invalid_argument("Clash 过滤正则字符集范围无效"));
                }
                items.push(ClassItem::Range(ch, end));
            } else {
                items.push(ClassItem::Single(ch));
            }
        }
        Err(AppError::invalid_argument("Clash 过滤正则字符集未闭合"))
    }

    fn single_char_fragment(&mut self, matcher: CharMatcher) -> AppResult<NfaFragment> {
        let end = self.push_state(NfaState::Jump { next: 0 })?;
        let start = self.push_state(NfaState::Char { matcher, next: end })?;
        Ok(NfaFragment { start, end })
    }
}

fn outbound_protocol_type(node: &Value) -> &str {
    node.get("protocol")
        .and_then(|protocol| protocol.get("type").and_then(Value::as_str))
        .or_else(|| node.get("type").and_then(Value::as_str))
        .or_else(|| node.get("protocol").and_then(Value::as_str))
        .unwrap_or("unknown")
}

/// Built-in / special non-proxy outbound types that must never be dropped by
/// node filters or latency-probe pruning.
pub(crate) fn is_builtin_or_special_outbound(node: &Value) -> bool {
    const BUILTIN_TAGS: &[&str] = &["direct", "block", "reject", "dns"];
    const SPECIAL_TYPES: &[&str] = &[
        "direct",
        "block",
        "reject",
        "dns",
        "selector",
        "urltest",
        "url_test",
        "fallback",
        "loadbalance",
        "load_balance",
        "relay",
    ];
    let protocol = outbound_protocol_type(node);
    if SPECIAL_TYPES
        .iter()
        .any(|kind| protocol.eq_ignore_ascii_case(kind))
    {
        return true;
    }
    node.get("tag")
        .and_then(Value::as_str)
        .is_some_and(|tag| BUILTIN_TAGS.iter().any(|b| tag.eq_ignore_ascii_case(b)))
}

/// Filter proxy nodes in `config` using `filter`, keeping built-in outbounds
/// intact and cleaning up `outbound_groups` and route/DNS/mode/WireGuard references.
///
/// If 0 proxy nodes survive or cleanup leaves an invalid configuration, returns a
/// clear error without mutating `config`.
pub(crate) fn apply_node_filter(config: &mut Value, filter: &str) -> AppResult<usize> {
    apply_node_filter_with_pending_rule_sets(config, filter, &[])
}

pub(crate) fn apply_node_filter_with_pending_rule_sets(
    config: &mut Value,
    filter: &str,
    pending_rule_set_tags: &[String],
) -> AppResult<usize> {
    let compiled = CompiledNodeFilter::compile(filter)?;
    let outbounds = config
        .get("outbounds")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::invalid_argument("配置缺少 outbounds 数组"))?;

    if compiled.is_empty() {
        let count = outbounds
            .iter()
            .filter(|node| !is_builtin_or_special_outbound(node))
            .count();
        return Ok(count);
    }

    let mut candidate = config.clone();
    let mut removed_tags = HashSet::new();
    let mut surviving_proxy_count = 0usize;

    {
        let outbounds_mut = candidate
            .get_mut("outbounds")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AppError::invalid_argument("配置缺少 outbounds 数组"))?;
        outbounds_mut.retain(|node| {
            if is_builtin_or_special_outbound(node) {
                return true;
            }
            let tag = node
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if compiled.matches_tag(tag) {
                surviving_proxy_count += 1;
                true
            } else {
                if !tag.is_empty() {
                    removed_tags.insert(tag.to_string());
                }
                false
            }
        });
    }

    if surviving_proxy_count == 0 {
        return Err(AppError::invalid_argument(FILTER_EMPTY_MATCH_MESSAGE));
    }

    if !removed_tags.is_empty() {
        cleanup_removed_outbound_references_with_pending_rule_sets(
            &mut candidate,
            &removed_tags,
            pending_rule_set_tags,
        )?;
    } else {
        validate_cleaned_config(&candidate, pending_rule_set_tags)?;
    }
    *config = candidate;
    Ok(surviving_proxy_count)
}

fn validate_cleaned_config(candidate: &Value, pending_rule_set_tags: &[String]) -> AppResult<()> {
    crate::services::route_integrity::validate(candidate)?;
    let check = if pending_rule_set_tags.is_empty() {
        candidate.clone()
    } else {
        let mut with_placeholders = candidate.clone();
        if let Some(route) = with_placeholders
            .get_mut("route")
            .and_then(Value::as_object_mut)
        {
            let rule_sets = route
                .entry("rule_sets".to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(arr) = rule_sets.as_array_mut() {
                for tag in pending_rule_set_tags {
                    let exists = arr
                        .iter()
                        .any(|entry| entry.get("tag").and_then(Value::as_str) == Some(tag.as_str()));
                    if !exists {
                        arr.push(json!({
                            "tag": tag,
                            "type": "file",
                            "path": format!("/tmp/znet-pending-{tag}.zrs"),
                            "format": "zrs"
                        }));
                    }
                }
            }
        }
        with_placeholders
    };
    zero_config::RuntimeConfig::parse(&check.to_string()).map_err(|err| {
        AppError::invalid_argument(format!(
            "移除节点后配置引用或策略组校验未通过，已保留旧材料: {err}"
        ))
    })?;
    Ok(())
}

fn is_relay_group(group: &serde_json::Map<String, Value>) -> bool {
    group
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("relay"))
}

fn is_builtin_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "direct" | "block" | "reject" | "dns"
    )
}

/// Remove `initial_removed_tags` from every `outbound_groups` entry and cascade-remove
/// any empty groups or `< 2`-member `relay` groups. NEVER falls back to `"direct"`.
/// Redirects remaining dangling references across `outbound_groups`, `/route/rules`,
/// `/route/final`, `/mode`, `/runtime/dns/servers/*/detour`, `/route/auto_outbounds`,
/// and WireGuard `outer_udp_proxy` to surviving proxy groups/nodes, then validates
/// with `route_integrity::validate` + `zero_config::RuntimeConfig::parse`.
fn cleanup_removed_outbound_references_with_pending_rule_sets(
    config: &mut Value,
    initial_removed_tags: &HashSet<String>,
    pending_rule_set_tags: &[String],
) -> AppResult<()> {
    let mut removed_tags = initial_removed_tags.clone();

    let surviving_proxy_nodes: Vec<String> = config
        .get("outbounds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|node| !is_builtin_or_special_outbound(node))
        .filter_map(|node| node.get("tag").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    if surviving_proxy_nodes.is_empty() {
        return Err(AppError::invalid_argument(FILTER_EMPTY_MATCH_MESSAGE));
    }

    // Step 1: Cascade-clean outbound_groups until fixed point.
    // Empty groups and relay groups with < 2 members are removed and added to `removed_tags`.
    loop {
        let mut newly_removed = Vec::new();
        if let Some(groups) = config
            .get_mut("outbound_groups")
            .and_then(Value::as_array_mut)
        {
            groups.retain_mut(|group| {
                let Some(obj) = group.as_object_mut() else {
                    return true;
                };
                let members_key = if obj.contains_key("proxies") {
                    "proxies"
                } else {
                    "outbounds"
                };
                let min_members = if is_relay_group(obj) { 2 } else { 1 };
                let remaining_len = if let Some(members) =
                    obj.get_mut(members_key).and_then(Value::as_array_mut)
                {
                    members.retain(|member| {
                        member
                            .as_str()
                            .is_none_or(|tag| !removed_tags.contains(tag))
                    });
                    members.len()
                } else {
                    0
                };
                if remaining_len < min_members {
                    if let Some(tag) = obj.get("tag").and_then(Value::as_str) {
                        if !tag.is_empty() && !removed_tags.contains(tag) {
                            newly_removed.push(tag.to_string());
                        }
                    }
                    return false;
                }
                let first_remaining = obj
                    .get(members_key)
                    .and_then(Value::as_array)
                    .and_then(|members| members.first())
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                for field in ["default", "selected"] {
                    if let Some(current) = obj.get(field).and_then(Value::as_str) {
                        if removed_tags.contains(current) {
                            if let Some(replacement) = first_remaining.as_ref() {
                                obj.insert(field.to_string(), Value::String(replacement.clone()));
                            } else {
                                obj.remove(field);
                            }
                        }
                    }
                }
                true
            });
        }
        if newly_removed.is_empty() {
            break;
        }
        for tag in newly_removed {
            removed_tags.insert(tag);
        }
    }

    // Step 2: Choose a surviving proxy fallback target (never `"direct"`).
    // Prefer a surviving non-builtin outbound group that contains at least one proxy target,
    // otherwise the first surviving concrete proxy node.
    let surviving_groups: Vec<String> = config
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| {
            let obj = group.as_object()?;
            let tag = obj.get("tag")?.as_str()?;
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            let has_proxy_member = obj
                .get(members_key)
                .and_then(Value::as_array)
                .is_some_and(|members| {
                    members
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|member| !is_builtin_tag(member))
                });
            (has_proxy_member && !is_builtin_tag(tag)).then(|| tag.to_owned())
        })
        .collect();

    let fallback_target = surviving_groups
        .first()
        .cloned()
        .or_else(|| surviving_proxy_nodes.first().cloned())
        .ok_or_else(|| AppError::invalid_argument(FILTER_EMPTY_MATCH_MESSAGE))?;

    // Step 3: Repair `/route/rules`, `/route/final`, and `/route/auto_outbounds`.
    if let Some(route) = config.get_mut("route").and_then(Value::as_object_mut) {
        if let Some(rules) = route.get_mut("rules").and_then(Value::as_array_mut) {
            for rule in rules.iter_mut() {
                if let Some(action) = rule.get_mut("action").and_then(Value::as_object_mut) {
                    if action
                        .get("outbound")
                        .and_then(Value::as_str)
                        .is_some_and(|tag| removed_tags.contains(tag))
                    {
                        action.insert(
                            "outbound".to_string(),
                            Value::String(fallback_target.clone()),
                        );
                    }
                }
            }
        }
        if let Some(final_action) = route.get_mut("final").and_then(Value::as_object_mut) {
            if final_action
                .get("outbound")
                .and_then(Value::as_str)
                .is_some_and(|tag| removed_tags.contains(tag))
            {
                final_action.insert(
                    "outbound".to_string(),
                    Value::String(fallback_target.clone()),
                );
            }
        }
        if let Some(auto_outbounds) = route
            .get_mut("auto_outbounds")
            .and_then(Value::as_array_mut)
        {
            auto_outbounds.retain(|entry| {
                entry
                    .as_str()
                    .is_none_or(|tag| !removed_tags.contains(tag))
            });
        }
    }

    // Step 4: Repair `/mode/outbound` (global mode outbound).
    if let Some(mode) = config.get_mut("mode").and_then(Value::as_object_mut) {
        if mode
            .get("outbound")
            .and_then(Value::as_str)
            .is_some_and(|tag| removed_tags.contains(tag))
        {
            mode.insert(
                "outbound".to_string(),
                Value::String(fallback_target.clone()),
            );
        }
    }

    // Step 5: Repair `/runtime/dns/servers/*/detour`.
    if let Some(servers) = config
        .pointer_mut("/runtime/dns/servers")
        .and_then(Value::as_object_mut)
    {
        for server in servers.values_mut() {
            if let Some(obj) = server.as_object_mut() {
                if obj
                    .get("detour")
                    .and_then(Value::as_str)
                    .is_some_and(|tag| removed_tags.contains(tag))
                {
                    obj.insert(
                        "detour".to_string(),
                        Value::String(fallback_target.clone()),
                    );
                }
            }
        }
    }

    // Step 6: Repair WireGuard `outer_udp_proxy` on surviving outbounds and endpoints.
    // Per zero-config, `outer_udp_proxy` must reference a surviving concrete outbound (not self)
    // or a valid surviving relay group that does not contain self.
    let concrete_relay_groups: Vec<(String, Vec<String>)> = config
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| {
            let obj = group.as_object()?;
            if !is_relay_group(obj) {
                return None;
            }
            let tag = obj.get("tag")?.as_str()?.to_owned();
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            let members: Vec<String> = obj
                .get(members_key)?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            Some((tag, members))
        })
        .collect();

    let pick_outer_udp_proxy = |self_tag: Option<&str>| -> Option<String> {
        surviving_proxy_nodes
            .iter()
            .find(|tag| Some(tag.as_str()) != self_tag)
            .cloned()
            .or_else(|| {
                concrete_relay_groups
                    .iter()
                    .find(|(_, members)| {
                        self_tag.is_none_or(|st| !members.iter().any(|m| m == st))
                    })
                    .map(|(tag, _)| tag.clone())
            })
    };

    for section in ["outbounds", "endpoints"] {
        if let Some(items) = config.get_mut(section).and_then(Value::as_array_mut) {
            for item in items.iter_mut() {
                let self_tag = item
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if let Some(protocol) = item.get_mut("protocol").and_then(Value::as_object_mut) {
                    if protocol
                        .get("outer_udp_proxy")
                        .and_then(Value::as_str)
                        .is_some_and(|tag| removed_tags.contains(tag))
                    {
                        let replacement = pick_outer_udp_proxy(self_tag.as_deref()).ok_or_else(
                            || {
                                AppError::invalid_argument(
                                    "WireGuard 出站引用的 outer_udp_proxy 已被移除且无其他可用代理出站",
                                )
                            },
                        )?;
                        protocol.insert(
                            "outer_udp_proxy".to_string(),
                            Value::String(replacement),
                        );
                    }
                }
            }
        }
    }

    validate_cleaned_config(config, pending_rule_set_tags)
}

// ── ② Website URL validation & safe raster site icon fetch ──────────────────

/// Validate an optional subscription provider website URL.
/// Empty or whitespace-only input returns `Ok(None)` (symmetric with `validate_node_filter`).
/// Only `http://` and `https://` URLs without embedded credentials are allowed.
pub(crate) fn validate_website_url(raw: &str) -> AppResult<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_WEBSITE_URL_LEN {
        return Err(AppError::invalid_argument(format!(
            "订阅官网链接长度不能超过 {MAX_WEBSITE_URL_LEN} 字符"
        )));
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        AppError::invalid_argument("订阅官网链接无效：仅支持标准 http:// 或 https:// 地址")
    })?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(AppError::invalid_argument(
            "订阅官网链接无效：仅支持不含用户名和密码的 http:// 或 https:// 地址",
        ));
    }
    Ok(Some(parsed.to_string()))
}

/// Construct a safe `<origin>/favicon.ico` URL from `website_url` (preferred) or
/// `subscription_url` (fallback). Strictly requires `http://` or `https://` with
/// no embedded credentials.
pub(crate) fn site_icon_url_for(
    website_url: Option<&str>,
    subscription_url: &str,
) -> Option<String> {
    let candidates = website_url
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .into_iter()
        .chain(std::iter::once(subscription_url.trim()));
    for candidate in candidates {
        let Ok(parsed) = reqwest::Url::parse(candidate) else {
            continue;
        };
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            continue;
        }
        let origin = parsed.origin().ascii_serialization();
        if origin == "null" || origin.is_empty() {
            continue;
        }
        return Some(format!("{origin}/favicon.ico"));
    }
    None
}

/// Verify raster image magic bytes (ICO, PNG, JPEG, WEBP only; strictly rejects
/// SVG, HTML, scripts, and payloads > 64 KiB) and encode as `data:image/<mime>;base64,...`.
pub(crate) fn encode_verified_site_icon(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_SITE_ICON_BYTES {
        return None;
    }
    let mime = if bytes.len() >= 4 && bytes[0..4] == [0x00, 0x00, 0x01, 0x00] {
        "image/x-icon"
    } else if bytes.len() >= 8
        && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    {
        "image/png"
    } else if bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF] {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(format!(
        "data:{mime};base64,{}",
        general_purpose::STANDARD.encode(bytes)
    ))
}

/// Fetch `<origin>/favicon.ico` through `znet_client_capabilities::network`
/// (reusing all SSRF, proxy-route, DialGate, redirect, and timeout defenses) with a
/// strict 64 KiB body cap and raster magic-byte verification.
///
/// Any failure degrades silently to `None` and NEVER blocks subscription import or sync.
pub(crate) fn fetch_site_icon_blocking(
    manager: &znet_client_core::capability::Manager,
    website_url: Option<&str>,
    subscription_url: &str,
    user_agent: &str,
    route_resolver: &super::RouteResolver,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
) -> Option<String> {
    fetch_site_icon_blocking_with_policy(
        manager,
        website_url,
        subscription_url,
        user_agent,
        route_resolver,
        batch,
        znet_client_capabilities::network::TargetAddressPolicy::PublicOnly,
    )
}

pub(crate) fn fetch_site_icon_blocking_with_policy(
    manager: &znet_client_core::capability::Manager,
    website_url: Option<&str>,
    subscription_url: &str,
    user_agent: &str,
    route_resolver: &super::RouteResolver,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> Option<String> {
    use znet_client_capabilities::network;
    let icon_url = site_icon_url_for(website_url, subscription_url)?;
    let lease = znet_client_capabilities::subscription::web_read(
        manager,
        "builtin.subscription.site_icon",
        MAX_SITE_ICON_BYTES,
    )
    .ok()?;
    let response = network::get_conditional_in_batch_with_route_resolver_and_policy(
        &lease,
        &icon_url,
        user_agent,
        MAX_SITE_ICON_BYTES,
        &[],
        &network::Validators::default(),
        target_policy,
        batch,
        |hop_url| route_resolver(hop_url),
    )
    .ok()?
    .take(&lease)
    .ok()?;
    if response.status != 200 {
        return None;
    }
    encode_verified_site_icon(&response.body)
}

pub(crate) async fn fetch_site_icon(
    manager: znet_client_core::capability::Manager,
    website_url: Option<String>,
    subscription_url: String,
    user_agent: String,
    route_resolver: super::RouteResolver,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        fetch_site_icon_blocking(
            &manager,
            website_url.as_deref(),
            &subscription_url,
            &user_agent,
            &route_resolver,
            batch.as_deref(),
        )
    })
    .await
    .ok()
    .flatten()
}

// ── ③ AEAD subscription payload decryption ───────────────────────────────────

#[derive(Deserialize)]
struct JsonEncryptedEnvelope {
    v: u32,
    alg: String,
    #[serde(default)]
    kdf: Option<String>,
    #[serde(default)]
    iter: Option<u32>,
    salt: String,
    nonce: String,
    ct: String,
}

fn decrypt_error() -> AppError {
    AppError::invalid_argument(DECRYPT_FAILURE_MESSAGE)
}

fn decode_b64_flexible(raw: &str) -> AppResult<Vec<u8>> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return Err(decrypt_error());
    }
    general_purpose::STANDARD
        .decode(cleaned)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(cleaned))
        .or_else(|_| general_purpose::URL_SAFE.decode(cleaned))
        .or_else(|_| general_purpose::URL_SAFE_NO_PAD.decode(cleaned))
        .map_err(|_| decrypt_error())
}

fn derive_aead_key(
    kdf: &str,
    iterations: u32,
    salt: &[u8],
    password: &str,
) -> AppResult<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    match kdf {
        "pbkdf2-sha256" => {
            if !(MIN_PBKDF2_ITERATIONS..=MAX_PBKDF2_ITERATIONS).contains(&iterations)
                || salt.len() < MIN_SALT_BYTES
                || salt.len() > MAX_SALT_BYTES
            {
                return Err(decrypt_error());
            }
            let iter = NonZeroU32::new(iterations).ok_or_else(decrypt_error)?;
            pbkdf2::derive(
                pbkdf2::PBKDF2_HMAC_SHA256,
                iter,
                salt,
                password.as_bytes(),
                &mut *key,
            );
        }
        "sha256" => {
            if salt.len() > MAX_SALT_BYTES {
                return Err(decrypt_error());
            }
            let mut hasher = Sha256::new();
            hasher.update(salt);
            hasher.update(password.as_bytes());
            let digest = hasher.finalize();
            key.copy_from_slice(&digest);
        }
        _ => return Err(decrypt_error()),
    }
    Ok(key)
}

fn open_aead_payload(
    alg_name: &str,
    key: &Zeroizing<[u8; 32]>,
    nonce_bytes: &[u8],
    ciphertext: &[u8],
) -> AppResult<String> {
    let algorithm = match alg_name {
        "aes-256-gcm" => &AES_256_GCM,
        "chacha20-poly1305" => &CHACHA20_POLY1305,
        _ => return Err(decrypt_error()),
    };
    if nonce_bytes.len() != NONCE_LEN || ciphertext.len() < algorithm.tag_len() {
        return Err(decrypt_error());
    }
    let unbound = UnboundKey::new(algorithm, &key[..]).map_err(|_| decrypt_error())?;
    let opening_key = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(nonce_bytes).map_err(|_| decrypt_error())?;
    let mut in_out = Zeroizing::new(ciphertext.to_vec());
    let plaintext = opening_key
        .open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| decrypt_error())?;
    String::from_utf8(plaintext.to_vec()).map_err(|_| decrypt_error())
}

/// Decrypt an authenticated subscription payload using `password`.
///
/// Supported envelopes (leading/trailing whitespace is ignored):
/// - JSON envelope:
///   `{"v":1,"alg":"aes-256-gcm"|"chacha20-poly1305","kdf":"pbkdf2-sha256"|"sha256","iter":100000,"salt":"<b64>","nonce":"<b64>","ct":"<b64>"}`
/// - Compact envelope:
///   `znet-enc:v1:<salt_b64>:<nonce_b64>:<ct_b64>` (PBKDF2-HMAC-SHA256 100,000 iter + AES-256-GCM)
///
/// Fails closed without leaking passwords or plaintext fragments.
pub(crate) fn decrypt_subscription_payload(raw_payload: &str, password: &str) -> AppResult<String> {
    let trimmed = raw_payload.trim();
    if password.is_empty()
        || trimmed.is_empty()
        || trimmed.len() > MAX_ENCRYPTED_PAYLOAD_BYTES
    {
        return Err(decrypt_error());
    }

    if let Some(rest) = trimmed.strip_prefix(COMPACT_ENVELOPE_PREFIX) {
        let mut parts = rest.split(':');
        let (Some(salt_b64), Some(nonce_b64), Some(ct_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(decrypt_error());
        };
        let salt = decode_b64_flexible(salt_b64)?;
        let nonce = decode_b64_flexible(nonce_b64)?;
        let ct = decode_b64_flexible(ct_b64)?;
        let key = derive_aead_key("pbkdf2-sha256", DEFAULT_PBKDF2_ITERATIONS, &salt, password)?;
        return open_aead_payload("aes-256-gcm", &key, &nonce, &ct);
    }

    if trimmed.starts_with('{') {
        let envelope: JsonEncryptedEnvelope =
            serde_json::from_str(trimmed).map_err(|_| decrypt_error())?;
        if envelope.v != 1 {
            return Err(decrypt_error());
        }
        let alg = envelope.alg.trim().to_ascii_lowercase();
        let kdf = envelope
            .kdf
            .as_deref()
            .unwrap_or("pbkdf2-sha256")
            .trim()
            .to_ascii_lowercase();
        let iter = envelope.iter.unwrap_or(DEFAULT_PBKDF2_ITERATIONS);
        let salt = if kdf == "sha256" && envelope.salt.trim().is_empty() {
            Vec::new()
        } else {
            decode_b64_flexible(&envelope.salt)?
        };
        let nonce = decode_b64_flexible(&envelope.nonce)?;
        let ct = decode_b64_flexible(&envelope.ct)?;
        let key = derive_aead_key(&kdf, iter, &salt, password)?;
        return open_aead_payload(&alg, &key, &nonce, &ct);
    }

    Err(decrypt_error())
}

/// Domain-separated SHA-256 digest of an optional decryption password.
/// Used exclusively for conditional-sync cache invalidation; never stores plaintext.
pub(crate) fn password_fingerprint(password: Option<&str>) -> Option<String> {
    let password = password.filter(|value| !value.is_empty())?;
    let mut hasher = Sha256::new();
    hasher.update(b"znet-subscription-decrypt-fingerprint-v1:");
    hasher.update(password.as_bytes());
    Some(format!("{:x}", hasher.finalize()))
}

// ── ④ Privacy-first anonymous device headers ─────────────────────────────────

fn anonymous_device_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "linux"
    }
}

fn load_or_create_anonymous_seed(dir: &Path) -> AppResult<Zeroizing<[u8; 32]>> {
    fs::create_dir_all(dir).map_err(|_| AppError::internal("无法创建匿名设备种子目录"))?;
    let path = dir.join(ANONYMOUS_SEED_FILE);
    if let Ok(bytes) = fs::read(&path) {
        if bytes.len() == 32 {
            let mut seed = Zeroizing::new([0u8; 32]);
            seed.copy_from_slice(&bytes);
            return Ok(seed);
        }
    }

    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *seed)
        .map_err(|_| AppError::internal("无法生成安全随机匿名设备种子"))?;

    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp_path = dir.join(format!("{ANONYMOUS_SEED_FILE}.tmp.{}", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp_path)
            .map_err(|_| AppError::internal("无法写入匿名设备种子文件"))?;
        file.write_all(&*seed)
            .and_then(|_| file.sync_all())
            .map_err(|_| AppError::internal("无法刷新匿名设备种子文件"))?;
        drop(file);
        fs::rename(&tmp_path, &path).map_err(|_| AppError::internal("无法保存匿名设备种子文件"))?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&path, &*seed).map_err(|_| AppError::internal("无法保存匿名设备种子文件"))?;
    }

    Ok(seed)
}

/// Build privacy-first anonymous device headers using a random 32-byte seed stored
/// in the app private data directory (zero username, hostname, MAC, or IMEI).
pub(crate) fn anonymous_device_headers() -> AppResult<BTreeMap<String, String>> {
    let dir = crate::services::data_dir()?;
    anonymous_device_headers_in_dir(&dir)
}

pub(crate) fn anonymous_device_headers_in_dir(dir: &Path) -> AppResult<BTreeMap<String, String>> {
    let seed = load_or_create_anonymous_seed(dir)?;
    let mut hasher = Sha256::new();
    hasher.update(b"znet-sink-anonymous-hwid-v1:");
    hasher.update(&*seed);
    let digest = hasher.finalize();
    let hwid: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let mut headers = BTreeMap::new();
    headers.insert("x-hwid".to_string(), hwid);
    headers.insert("x-device-os".to_string(), anonymous_device_os().to_string());
    headers.insert("x-ver-os".to_string(), "1".to_string());
    headers.insert("x-device-model".to_string(), "ZNet-Sink".to_string());
    Ok(headers)
}

// ── ⑤ Strip imported route rules & rule-sets ─────────────────────────────────

fn value_references_rule_set(value: &Value) -> bool {
    match value {
        Value::Object(obj) => {
            if obj.get("type").and_then(Value::as_str) == Some("rule_set") {
                return true;
            }
            obj.values().any(value_references_rule_set)
        }
        Value::Array(items) => items.iter().any(value_references_rule_set),
        _ => false,
    }
}

/// Remove imported `/route/rules` and `/route/rule_sets` when the user opted out
/// of preserving subscription/profile routing rules (`preserve_rules == Some(false)`).
/// Also strips dangling rule-set references from `/route/bypass` and `/runtime/dns/dispatch`
/// so `route_integrity::validate` stays clean.
pub(crate) fn strip_imported_route_rules(config: &mut Value) {
    if let Some(route) = config.get_mut("route").and_then(Value::as_object_mut) {
        route.remove("rules");
        route.remove("rule_sets");
        route.remove("geoip_database");
        if let Some(bypass) = route.get_mut("bypass").and_then(Value::as_array_mut) {
            bypass.retain(|cond| !value_references_rule_set(cond));
            if bypass.is_empty() {
                route.remove("bypass");
            }
        }
    }
    if let Some(dispatch) = config
        .pointer_mut("/runtime/dns/dispatch")
        .and_then(Value::as_array_mut)
    {
        dispatch.retain(|entry| {
            entry
                .get("condition")
                .is_none_or(|cond| !value_references_rule_set(cond))
        });
    }
}

// ── ⑥ Safe post-probe failed-node pruning ────────────────────────────────────

/// Remove confirmed timed-out/failed proxy nodes from `config` and synchronize
/// `outbound_groups` and route/DNS/mode/WireGuard references.
///
/// Safety guard: if pruning would leave 0 usable proxy nodes (e.g. device offline)
/// or fail native validation, refuses to mutate `config` and returns `0`.
pub(crate) fn prune_failed_nodes(config: &mut Value, failed_tags: &HashSet<String>) -> usize {
    if failed_tags.is_empty() {
        return 0;
    }
    let Some(outbounds) = config.get("outbounds").and_then(Value::as_array) else {
        return 0;
    };

    let mut total_proxy_nodes = 0usize;
    let mut removable_tags = HashSet::new();
    for node in outbounds {
        if is_builtin_or_special_outbound(node) {
            continue;
        }
        total_proxy_nodes += 1;
        if let Some(tag) = node.get("tag").and_then(Value::as_str) {
            if failed_tags.contains(tag) {
                removable_tags.insert(tag.to_string());
            }
        }
    }

    if removable_tags.is_empty() || removable_tags.len() >= total_proxy_nodes {
        return 0;
    }

    let mut candidate = config.clone();
    let mut removed_count = 0usize;
    if let Some(outbounds_mut) = candidate.get_mut("outbounds").and_then(Value::as_array_mut) {
        outbounds_mut.retain(|node| {
            if is_builtin_or_special_outbound(node) {
                return true;
            }
            let drop_node = node
                .get("tag")
                .and_then(Value::as_str)
                .is_some_and(|tag| removable_tags.contains(tag));
            if drop_node {
                removed_count += 1;
                false
            } else {
                true
            }
        });
    }

    if removed_count == 0 {
        return 0;
    }
    if cleanup_removed_outbound_references_with_pending_rule_sets(
        &mut candidate,
        &removable_tags,
        &[],
    )
    .is_err()
    {
        return 0;
    }
    *config = candidate;
    removed_count
}

/// Extract all countable proxy node tags from a Zero JSON configuration.
pub(crate) fn proxy_node_tags(config: &Value) -> Vec<String> {
    config
        .get("outbounds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|node| !is_builtin_or_special_outbound(node))
        .filter_map(|node| node.get("tag").and_then(Value::as_str))
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect()
}

// ── Test helpers & comprehensive unit tests ──────────────────────────────────

#[cfg(test)]
pub(crate) fn encrypt_subscription_payload_json(
    plaintext: &str,
    password: &str,
    alg: &str,
    kdf: &str,
    iter: u32,
) -> String {
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::fill(&mut salt).expect("random salt");
    getrandom::fill(&mut nonce_bytes).expect("random nonce");
    let key = derive_aead_key(kdf, iter, &salt, password).expect("derive key");
    let algorithm = match alg {
        "aes-256-gcm" => &AES_256_GCM,
        "chacha20-poly1305" => &CHACHA20_POLY1305,
        other => panic!("unsupported test alg: {other}"),
    };
    let sealing_key =
        LessSafeKey::new(UnboundKey::new(algorithm, &key[..]).expect("unbound key"));
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = plaintext.as_bytes().to_vec();
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut buf)
        .expect("seal");
    json!({
        "v": 1,
        "alg": alg,
        "kdf": kdf,
        "iter": iter,
        "salt": general_purpose::STANDARD.encode(salt),
        "nonce": general_purpose::STANDARD.encode(nonce_bytes),
        "ct": general_purpose::STANDARD.encode(buf),
    })
    .to_string()
}

#[cfg(test)]
pub(crate) fn encrypt_subscription_payload_compact(plaintext: &str, password: &str) -> String {
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::fill(&mut salt).expect("random salt");
    getrandom::fill(&mut nonce_bytes).expect("random nonce");
    let key = derive_aead_key("pbkdf2-sha256", DEFAULT_PBKDF2_ITERATIONS, &salt, password)
        .expect("derive key");
    let sealing_key =
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key[..]).expect("unbound key"));
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = plaintext.as_bytes().to_vec();
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut buf)
        .expect("seal");
    format!(
        "{COMPACT_ENVELOPE_PREFIX}{}:{}:{}",
        general_purpose::STANDARD.encode(salt),
        general_purpose::STANDARD.encode(nonce_bytes),
        general_purpose::STANDARD.encode(buf)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn sample_config() -> Value {
        json!({
            "inbounds": [
                {
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 10808 },
                    "protocol": { "type": "mixed" }
                }
            ],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "block", "protocol": { "type": "block" } },
                { "tag": "HK-01-IEPL", "protocol": { "type": "trojan", "server": "1.1.1.1", "port": 443, "password": "p" } },
                { "tag": "HK-02-Expired", "protocol": { "type": "trojan", "server": "1.1.1.2", "port": 443, "password": "p" } },
                { "tag": "JP-01-Fast", "protocol": { "type": "trojan", "server": "1.1.1.3", "port": 443, "password": "p" } },
                { "tag": "US-01-Slow", "protocol": { "type": "trojan", "server": "1.1.1.4", "port": 443, "password": "p" } }
            ],
            "outbound_groups": [
                {
                    "tag": "Proxy",
                    "type": "selector",
                    "outbounds": ["HK-01-IEPL", "HK-02-Expired", "JP-01-Fast", "US-01-Slow"],
                    "default": "US-01-Slow"
                },
                {
                    "tag": "US-Only",
                    "type": "url_test",
                    "outbounds": ["US-01-Slow"]
                }
            ],
            "route": {
                "rule_sets": [
                    { "tag": "cn-domain", "type": "file", "path": "/tmp/cn.zrs", "format": "zrs" }
                ],
                "rules": [
                    {
                        "condition": { "type": "rule_set", "tag": "cn-domain" },
                        "action": { "type": "route", "outbound": "direct" }
                    },
                    {
                        "condition": { "type": "domain", "values": ["example.com"] },
                        "action": { "type": "route", "outbound": "US-01-Slow" }
                    }
                ],
                "final": { "type": "route", "outbound": "Proxy" }
            }
        })
    }

    #[test]
    fn node_filter_supports_and_or_negation_anchors_and_group_cleanup() {
        let mut cfg = sample_config();
        let remaining = apply_node_filter(&mut cfg, "^hk|jp, !expired\n!.+slow$").unwrap();
        assert_eq!(remaining, 2);

        let tags: Vec<&str> = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|node| node["tag"].as_str())
            .collect();
        assert_eq!(tags, vec!["direct", "block", "HK-01-IEPL", "JP-01-Fast"]);

        let proxy_group = &cfg["outbound_groups"][0];
        assert_eq!(
            proxy_group["outbounds"],
            json!(["HK-01-IEPL", "JP-01-Fast"])
        );
        assert_eq!(proxy_group["default"], json!("HK-01-IEPL"));

        // Empty group `US-Only` must be cascade-removed (NEVER rewritten to `"direct"`).
        assert_eq!(cfg["outbound_groups"].as_array().unwrap().len(), 1);
        assert_eq!(cfg["outbound_groups"][0]["tag"], json!("Proxy"));

        // Route rule pointing directly at removed node was safely redirected to surviving proxy group.
        assert_eq!(cfg["route"]["rules"][1]["action"]["outbound"], json!("Proxy"));
    }

    #[test]
    fn cleanup_cascades_empty_and_underfilled_relay_groups_and_repairs_mode_dns_auto_wg() {
        let priv_key = general_purpose::STANDARD.encode([1u8; 32]);
        let pub_key = general_purpose::STANDARD.encode([2u8; 32]);
        let mut cfg = json!({
            "inbounds": [
                {
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 10808 },
                    "protocol": { "type": "mixed" }
                }
            ],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "HK-Keep", "protocol": { "type": "trojan", "server": "1.1.1.1", "port": 443, "password": "p" } },
                { "tag": "US-Drop", "protocol": { "type": "trojan", "server": "1.1.1.2", "port": 443, "password": "p" } },
                {
                    "tag": "WG-Keep",
                    "protocol": {
                        "type": "wireguard",
                        "private_key": priv_key,
                        "addresses": ["10.0.0.2/32"],
                        "outer_udp_proxy": "US-Drop",
                        "peers": [{
                            "public_key": pub_key,
                            "endpoint": "1.2.3.4:51820",
                            "allowed_ips": ["0.0.0.0/0"]
                        }]
                    }
                }
            ],
            "outbound_groups": [
                { "tag": "Proxy", "type": "selector", "outbounds": ["HK-Keep", "Bad-Relay"] },
                { "tag": "Bad-Relay", "type": "relay", "proxies": ["HK-Keep", "US-Drop"] }
            ],
            "mode": { "type": "global", "outbound": "Bad-Relay" },
            "route": {
                "auto_outbounds": ["US-Drop", "WG-Keep"],
                "final": { "type": "route", "outbound": "Bad-Relay" }
            },
            "runtime": {
                "dns": {
                    "servers": {
                        "local": { "type": "system" },
                        "remote": { "type": "udp", "host": "1.1.1.1", "port": 53, "detour": "Bad-Relay" }
                    },
                    "default_server": "remote",
                    "policy": { "node_server": "local" }
                }
            }
        });
        let remaining = apply_node_filter(&mut cfg, "!US-Drop").unwrap();
        assert_eq!(remaining, 2);
        // Underfilled relay group (<2 members) is cascade-removed and stripped from Proxy.
        assert_eq!(cfg["outbound_groups"].as_array().unwrap().len(), 1);
        assert_eq!(cfg["outbound_groups"][0]["tag"], json!("Proxy"));
        assert_eq!(cfg["outbound_groups"][0]["outbounds"], json!(["HK-Keep"]));
        // Mode, route.final, DNS detour, route.auto_outbounds, and WireGuard outer_udp_proxy repaired.
        assert_eq!(cfg["mode"]["outbound"], json!("Proxy"));
        assert_eq!(cfg["route"]["final"]["outbound"], json!("Proxy"));
        assert_eq!(cfg["runtime"]["dns"]["servers"]["remote"]["detour"], json!("Proxy"));
        assert_eq!(cfg["route"]["auto_outbounds"], json!(["WG-Keep"]));
        let wg = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "WG-Keep")
            .unwrap();
        assert_eq!(wg["protocol"]["outer_udp_proxy"], json!("HK-Keep"));
    }

    #[test]
    fn site_icon_magic_bytes_accept_raster_and_reject_svg_html_or_oversize() {
        assert_eq!(
            site_icon_url_for(
                Some("https://portal.example.com/user/panel?a=1"),
                "https://sub.example.net/feed"
            ),
            Some("https://portal.example.com/favicon.ico".to_string())
        );
        assert_eq!(
            site_icon_url_for(None, "http://sub.example.net:8443/feed"),
            Some("http://sub.example.net:8443/favicon.ico".to_string())
        );
        assert_eq!(
            site_icon_url_for(Some("https://user:pass@portal.example.com"), "javascript:alert(1)"),
            None
        );

        let ico = encode_verified_site_icon(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]).unwrap();
        assert!(ico.starts_with("data:image/x-icon;base64,"));
        let png = encode_verified_site_icon(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00])
            .unwrap();
        assert!(png.starts_with("data:image/png;base64,"));
        let jpeg = encode_verified_site_icon(&[0xFF, 0xD8, 0xFF, 0xE0]).unwrap();
        assert!(jpeg.starts_with("data:image/jpeg;base64,"));
        let webp = encode_verified_site_icon(b"RIFF\x00\x00\x00\x00WEBPVP8 ").unwrap();
        assert!(webp.starts_with("data:image/webp;base64,"));

        // Reject SVG, HTML, scripts, empty, and > 64 KiB payloads.
        assert!(encode_verified_site_icon(b"<svg onload=alert(1)></svg>").is_none());
        assert!(encode_verified_site_icon(b"<!DOCTYPE html><script>alert(1)</script>").is_none());
        assert!(encode_verified_site_icon(b"").is_none());
        let mut oversized = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        oversized.resize(MAX_SITE_ICON_BYTES + 1, 0);
        assert!(encode_verified_site_icon(&oversized).is_none());
    }

    #[test]
    fn node_filter_rejects_zero_matches_without_mutating_config() {
        let mut cfg = sample_config();
        let original = cfg.clone();
        let err = apply_node_filter(&mut cfg, "^NONEXISTENT$").unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("未匹配到任何节点"));
        assert_eq!(cfg, original);
    }

    #[test]
    fn node_filter_is_immune_to_redos_and_enforces_length_bounds() {
        // Classic pathological ReDoS-style pattern with many consecutive quantifiers.
        let evil_pattern = "a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+a+b";
        let compiled = CompiledNodeFilter::compile(evil_pattern).unwrap();
        let long_input = "a".repeat(2000);
        let started = Instant::now();
        assert!(!compiled.matches_tag(&long_input));
        assert!(
            started.elapsed().as_millis() < 200,
            "bounded NFA filter must complete in linear time"
        );

        let too_long = "a".repeat(MAX_PATTERN_CHARS + 1);
        assert!(validate_node_filter(&too_long).is_err());
    }

    #[test]
    fn website_url_validation_allows_http_https_and_rejects_dangerous_schemes_or_creds() {
        assert_eq!(
            validate_website_url("  https://portal.example.com/user?tab=1  ").unwrap(),
            Some("https://portal.example.com/user?tab=1".to_string())
        );
        assert_eq!(
            validate_website_url("http://example.com").unwrap(),
            Some("http://example.com/".to_string())
        );
        assert_eq!(validate_website_url("").unwrap(), None);
        assert_eq!(validate_website_url("   ").unwrap(), None);
        assert!(validate_website_url("javascript:alert(1)").is_err());
        assert!(validate_website_url("file:///etc/passwd").is_err());
        assert!(validate_website_url("https://user:pass@example.com").is_err());
        assert!(validate_website_url(&format!("https://example.com/{}", "a".repeat(2050))).is_err());
    }

    #[test]
    fn aead_decryption_round_trips_json_and_compact_envelopes_and_fails_closed() {
        let secret = "correct-horse-battery-staple";
        let plaintext = "proxies:\n  - name: HK-1\n";

        let json_aes =
            encrypt_subscription_payload_json(plaintext, secret, "aes-256-gcm", "pbkdf2-sha256", 1000);
        assert_eq!(
            decrypt_subscription_payload(&format!("  {json_aes}\n"), secret).unwrap(),
            plaintext
        );

        let json_chacha = encrypt_subscription_payload_json(
            plaintext,
            secret,
            "chacha20-poly1305",
            "sha256",
            1,
        );
        assert_eq!(
            decrypt_subscription_payload(&json_chacha, secret).unwrap(),
            plaintext
        );

        let compact = encrypt_subscription_payload_compact(plaintext, secret);
        assert_eq!(
            decrypt_subscription_payload(&compact, secret).unwrap(),
            plaintext
        );

        // Wrong password fails closed without leaking password or plaintext.
        let err = decrypt_subscription_payload(&compact, "wrong-password").unwrap_err();
        assert_eq!(err.message, DECRYPT_FAILURE_MESSAGE);
        assert!(!err.message.contains("wrong-password"));
        assert!(!err.message.contains("HK-1"));

        // Tampered ciphertext fails closed.
        let mut tampered = compact.clone();
        tampered.pop();
        tampered.push(if compact.ends_with('A') { 'B' } else { 'A' });
        assert!(decrypt_subscription_payload(&tampered, secret).is_err());

        // Excessive PBKDF2 iteration count rejected to prevent DoS.
        let dos_json = json!({
            "v": 1,
            "alg": "aes-256-gcm",
            "kdf": "pbkdf2-sha256",
            "iter": 9_999_999,
            "salt": general_purpose::STANDARD.encode([1u8; 16]),
            "nonce": general_purpose::STANDARD.encode([2u8; 12]),
            "ct": general_purpose::STANDARD.encode([3u8; 32]),
        })
        .to_string();
        assert!(decrypt_subscription_payload(&dos_json, secret).is_err());
    }

    #[test]
    fn anonymous_device_headers_are_stable_and_contain_zero_pii() {
        let temp = tempfile::tempdir().unwrap();
        let first = anonymous_device_headers_in_dir(temp.path()).unwrap();
        let second = anonymous_device_headers_in_dir(temp.path()).unwrap();
        assert_eq!(first, second);

        let hwid = first.get("x-hwid").unwrap();
        assert_eq!(hwid.len(), 32);
        assert!(hwid.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert_eq!(first.get("x-ver-os").map(String::as_str), Some("1"));
        assert_eq!(
            first.get("x-device-model").map(String::as_str),
            Some("ZNet-Sink")
        );
        assert!(matches!(
            first.get("x-device-os").map(String::as_str),
            Some("macos" | "windows" | "android" | "ios" | "linux")
        ));

        // Ensure no system username or hostname appears anywhere in the headers.
        let joined = first
            .iter()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        for env_key in ["USER", "USERNAME", "HOSTNAME"] {
            if let Ok(value) = std::env::var(env_key) {
                let value = value.trim().to_lowercase();
                if value.len() >= 3 {
                    assert!(!joined.contains(&value), "header leaked {env_key}");
                }
            }
        }
    }

    #[test]
    fn strip_imported_route_rules_removes_rules_and_rule_sets_cleanly() {
        let mut cfg = sample_config();
        cfg["route"]["geoip_database"] = json!("/tmp/geoip.mmdb");
        strip_imported_route_rules(&mut cfg);
        assert!(cfg.pointer("/route/rules").is_none());
        assert!(cfg.pointer("/route/rule_sets").is_none());
        assert!(cfg.pointer("/route/geoip_database").is_none());
        assert!(cfg.pointer("/route/final").is_some());
        crate::services::route_integrity::validate(&cfg).unwrap();
    }

    #[test]
    fn prune_failed_nodes_removes_failed_nodes_but_refuses_to_empty_all() {
        let mut cfg = sample_config();
        let failed = HashSet::from(["US-01-Slow".to_string(), "HK-02-Expired".to_string()]);
        let removed = prune_failed_nodes(&mut cfg, &failed);
        assert_eq!(removed, 2);
        assert_eq!(proxy_node_tags(&cfg), vec!["HK-01-IEPL", "JP-01-Fast"]);
        assert_eq!(cfg["outbound_groups"].as_array().unwrap().len(), 1);
        assert_eq!(cfg["outbound_groups"][0]["tag"], json!("Proxy"));

        // Attempting to prune all remaining nodes must be refused (0-node safety guard).
        let before = cfg.clone();
        let all_remaining = HashSet::from(["HK-01-IEPL".to_string(), "JP-01-Fast".to_string()]);
        assert_eq!(prune_failed_nodes(&mut cfg, &all_remaining), 0);
        assert_eq!(cfg, before);
    }

    #[test]
    fn clash_regex_supports_common_patterns_and_is_redos_immune() {
        let ci = ClashRegex::compile("(?i)^(hk|sg|日本)[- ]\\d+").unwrap();
        assert!(ci.is_match("HK-01"));
        assert!(ci.is_match("sg 23"));
        assert!(ci.is_match("日本-7"));
        assert!(!ci.is_match("US-HK-01"));

        let alt = ClashRegex::compile("(?i)(expired|剩余|到期)").unwrap();
        assert!(alt.is_match("节点-Expired"));
        assert!(alt.is_match("剩余流量 10GB"));
        assert!(!alt.is_match("HK-Edge-01"));

        // Reject unsupported lookahead, unclosed paren, and oversized pattern.
        assert!(ClashRegex::compile("^(?!HK).*").is_err());
        assert!(ClashRegex::compile("(HK|SG").is_err());
        assert!(ClashRegex::compile(&"a".repeat(MAX_CLASH_REGEX_BYTES + 1)).is_err());

        // Classic catastrophic backtracking pattern finishes in linear time.
        let redos = ClashRegex::compile("(a+)+b").unwrap();
        let evil = format!("{}c", "a".repeat(200));
        assert!(!redos.is_match(&evil));

        // Bounded {m,n} quantifiers work accurately instead of matching literal `{2}`.
        let exact_rep = ClashRegex::compile("HK{2}").unwrap();
        assert!(exact_rep.is_match("HKK-01"));
        assert!(!exact_rep.is_match("HK-01"));
        assert!(!exact_rep.is_match("HK{2}"));

        let range_rep = ClashRegex::compile("^HK[0-9]{1,3}$").unwrap();
        assert!(range_rep.is_match("HK1"));
        assert!(range_rep.is_match("HK123"));
        assert!(!range_rep.is_match("HK1234"));

        // Unsupported / out-of-bounds quantifiers and assertions return Err (never silently relaxed).
        assert!(ClashRegex::compile("HK{999}").is_err());
        assert!(ClashRegex::compile("HK{3,1}").is_err());
        assert!(ClashRegex::compile("HK{bad}").is_err());
        assert!(ClashRegex::compile("\\bHK\\b").is_err());

        // Step budget and input length caps reject oversized inputs cleanly.
        let overlong = "a".repeat(MAX_CLASH_REGEX_INPUT_CHARS + 1);
        let mut budget = MAX_CLASH_REGEX_STEPS_PER_GROUP;
        assert!(exact_rep.is_match_with_budget(&overlong, &mut budget).is_err());

        let mut tiny_budget = 1usize;
        assert!(exact_rep.is_match_with_budget("HKK-01", &mut tiny_budget).is_err());
    }

    #[test]
    fn fetch_site_icon_rejects_loopback_target_with_zero_connections() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let local_sub = format!("http://{}/sub", listener.local_addr().unwrap());

        let manager = znet_client_core::capability::Manager::default();
        let resolver: super::super::RouteResolver = std::sync::Arc::new(|_| {
            Ok(znet_client_capabilities::network::HopRoute::Static(
                znet_client_capabilities::network::Route::Direct,
            ))
        });
        let icon = fetch_site_icon_blocking(
            &manager,
            Some(&local_sub),
            &local_sub,
            "ZNet-Sink/test",
            &resolver,
            None,
        );
        assert_eq!(icon, None);
        assert!(
            matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "favicon fetch must not connect to loopback address"
        );
    }

    #[test]
    fn fetch_site_icon_degrades_to_none_on_proxied_domain_under_public_only_with_zero_connections() {
        use std::net::TcpListener;

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy_listener.set_nonblocking(true).unwrap();
        let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());

        let manager = znet_client_core::capability::Manager::default();
        let resolver: super::super::RouteResolver = std::sync::Arc::new(move |_| {
            Ok(znet_client_capabilities::network::HopRoute::Static(
                znet_client_capabilities::network::Route::Proxy(proxy_url.clone()),
            ))
        });
        let icon = fetch_site_icon_blocking(
            &manager,
            Some("https://portal.example.com"),
            "https://portal.example.com/sub",
            "ZNet-Sink/test",
            &resolver,
            None,
        );
        assert_eq!(icon, None);
        assert!(
            matches!(proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "favicon fetch must fail closed on proxied domain under PublicOnly with 0 proxy connections"
        );
    }
}
