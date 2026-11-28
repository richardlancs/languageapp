//! Coach cache: an in-memory LRU in front of an optional persistent store.
//!
//! The key ([`crate::cache_key`]) holds the L1, the error pattern, the level and
//! the UI language, not the words, so one entry serves many attempts. Stored
//! text is a template: each quoted finding word becomes `{w0}`, `{w1}`, ... (or
//! `{W0}` when capitalised) and is filled with the new request's words on a
//! hit. A hit is re-validated against the new request before use.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use clearspeak_domain::{CoachRequest, Phoneme};
use serde::{Deserialize, Serialize};

use crate::guard::norm_word;

/// One cached coach message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedCoach {
    /// Message with `{wN}`/`{WN}` placeholders for the findings' distinct words.
    pub template: String,
    /// The words the template was made from (checked to be absent on reuse).
    pub source_words: Vec<String>,
    /// Phonemes the message mentions.
    pub phonemes: Vec<Phoneme>,
    /// Provider that wrote it.
    pub provider: String,
    /// Model that wrote it.
    pub model: String,
}

/// A durable cache behind the in-memory LRU (for example a Postgres table).
/// Implementations must not fail loudly: a miss or a write error is fine.
#[async_trait::async_trait]
pub trait PersistentCoachCache: Send + Sync + 'static {
    /// Entry for `key`, if any.
    async fn get(&self, key: &str) -> Option<CachedCoach>;
    /// Store an entry.
    async fn put(&self, key: &str, value: &CachedCoach);
}

/// A small least-recently-used map.
#[derive(Debug)]
pub struct LruCache<V> {
    capacity: usize,
    tick: u64,
    map: HashMap<String, (V, u64)>,
    order: BTreeMap<u64, String>,
}

impl<V: Clone> LruCache<V> {
    /// A cache holding at most `capacity` entries (`0` disables it).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            tick: 0,
            map: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    /// Entries held.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Look up and mark as recently used.
    pub fn get(&mut self, key: &str) -> Option<V> {
        self.tick += 1;
        let tick = self.tick;
        let (v, t) = self.map.get_mut(key)?;
        self.order.remove(t);
        *t = tick;
        self.order.insert(tick, key.to_owned());
        Some(v.clone())
    }

    /// Insert, evicting the least recently used entry when full.
    pub fn put(&mut self, key: &str, value: V) {
        if self.capacity == 0 {
            return;
        }
        self.tick += 1;
        if let Some((_, old)) = self.map.remove(key) {
            self.order.remove(&old);
        }
        while self.map.len() >= self.capacity {
            let Some((&t, _)) = self.order.iter().next() else {
                break;
            };
            if let Some(k) = self.order.remove(&t) {
                self.map.remove(&k);
            }
        }
        self.map.insert(key.to_owned(), (value, self.tick));
        self.order.insert(self.tick, key.to_owned());
    }
}

/// Thread-safe LRU of coach entries.
pub(crate) struct MemoryCache(Mutex<LruCache<CachedCoach>>);

impl MemoryCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self(Mutex::new(LruCache::new(capacity)))
    }
    pub(crate) fn get(&self, key: &str) -> Option<CachedCoach> {
        self.0.lock().ok()?.get(key)
    }
    pub(crate) fn put(&self, key: &str, v: CachedCoach) {
        if let Ok(mut g) = self.0.lock() {
            g.put(key, v);
        }
    }
    pub(crate) fn len(&self) -> usize {
        self.0.lock().map(|g| g.len()).unwrap_or(0)
    }
}

/// Distinct finding words, in order.
pub(crate) fn finding_words(request: &CoachRequest) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in &request.findings {
        let w = norm_word(&f.word);
        if !w.is_empty() && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Turn a validated message into a template. `None` when it cannot be reused
/// safely: it mentions a word that is not a finding word, or already holds
/// braces.
pub(crate) fn make_template(
    request: &CoachRequest,
    message: &str,
    mentioned_words: &[String],
) -> Option<String> {
    // Braces would clash with placeholders; digits (a score) are attempt-specific.
    if message.contains(['{', '}']) || message.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let fw = finding_words(request);
    if mentioned_words.iter().any(|w| !fw.contains(&norm_word(w))) {
        return None;
    }
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some((start, open, close)) = next_quote(rest) {
        let after = &rest[start + open.len_utf8()..];
        let Some(end) = after.find(close) else {
            break;
        };
        let inner = &after[..end];
        out.push_str(&rest[..start + open.len_utf8()]);
        match fw.iter().position(|w| *w == norm_word(inner)) {
            Some(i) if inner.trim() == inner && !inner.is_empty() => {
                let cap = inner.chars().next().is_some_and(char::is_uppercase);
                out.push_str(&format!("{{{}{i}}}", if cap { 'W' } else { 'w' }));
            }
            _ => out.push_str(inner),
        }
        out.push(close);
        rest = &after[end + close.len_utf8()..];
    }
    out.push_str(rest);
    // Unquoted finding words would leak into other attempts: refuse.
    let lower = out.to_lowercase();
    if fw.iter().any(|w| contains_word(&lower, w)) {
        return None;
    }
    Some(out)
}

/// Fill a template with a request's finding words.
pub(crate) fn fill_template(request: &CoachRequest, template: &str) -> Option<String> {
    let fw = finding_words(request);
    let mut out = template.to_owned();
    for (i, w) in fw.iter().enumerate() {
        out = out.replace(&format!("{{w{i}}}"), w);
        let mut c = w.chars();
        let cap: String = c
            .next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default();
        out = out.replace(&format!("{{W{i}}}"), &cap);
    }
    if out.contains(['{', '}']) {
        return None;
    }
    Some(out)
}

/// True if `text` (lower case) contains `word` as a whole word.
pub(crate) fn contains_word(text: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(pos) = text[from..].find(word) {
        let s = from + pos;
        let e = s + word.len();
        let before = text[..s].chars().next_back();
        let after = text[e..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if boundary(before) && boundary(after) {
            return true;
        }
        from = s + word.len().max(1);
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

fn next_quote(s: &str) -> Option<(usize, char, char)> {
    s.char_indices().find_map(|(i, c)| match c {
        '"' => Some((i, '"', '"')),
        '“' => Some((i, '“', '”')),
        '「' => Some((i, '「', '」')),
        '『' => Some((i, '『', '』')),
        '«' => Some((i, '«', '»')),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_oldest() {
        let mut c = LruCache::new(2);
        c.put("a", 1);
        c.put("b", 2);
        assert_eq!(c.get("a"), Some(1));
        c.put("c", 3);
        assert_eq!(c.get("b"), None);
        assert_eq!(c.get("a"), Some(1));
        assert_eq!(c.get("c"), Some(3));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn zero_capacity_disables() {
        let mut c = LruCache::new(0);
        c.put("a", 1);
        assert_eq!(c.get("a"), None);
    }

    #[test]
    fn whole_words() {
        assert!(contains_word("say think now", "think"));
        assert!(!contains_word("rethinking", "think"));
        assert!(contains_word("「think」", "think"));
    }
}
