//! Disk-backed LRU cache used for images, metadata and other small blobs.
//!
//! The index lives in `<root>/index.json`; blobs are stored under
//! `<root>/<sha256(key)>.<ext>`. All public methods are safe to call from
//! multiple threads.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vesper_core::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: u64,
    pub max_bytes: u64,
    pub root: String,
}

#[derive(Debug, Clone)]
pub struct CachedBlob {
    pub key: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    file: String,
    size: u64,
    content_type: String,
    last_used: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    seq: u64,
    entries: HashMap<String, Entry>,
}

struct Inner {
    entries: HashMap<String, Entry>,
    total_bytes: u64,
    seq: u64,
    dirty: bool,
}

pub struct DiskCache {
    root: PathBuf,
    max_bytes: u64,
    inner: Mutex<Inner>,
}

impl DiskCache {
    pub fn open(root: impl Into<PathBuf>, max_bytes: u64) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let index_path = root.join("index.json");
        let mut inner = Inner {
            entries: HashMap::new(),
            total_bytes: 0,
            seq: 0,
            dirty: false,
        };
        if let Ok(text) = fs::read_to_string(&index_path) {
            if let Ok(index) = serde_json::from_str::<IndexFile>(&text) {
                inner.entries = index.entries;
                inner.seq = index.seq;
            }
        }
        // Drop entries whose files vanished and recompute the byte total.
        let mut missing = Vec::new();
        let mut total = 0u64;
        for (key, entry) in &inner.entries {
            let path = root.join(&entry.file);
            match fs::metadata(&path) {
                Ok(meta) if meta.is_file() => total += entry.size,
                _ => missing.push(key.clone()),
            }
        }
        for key in missing {
            inner.entries.remove(&key);
            inner.dirty = true;
        }
        inner.total_bytes = total;
        let cache = Self {
            root,
            max_bytes,
            inner: Mutex::new(inner),
        };
        let dirty = {
            let mut guard = cache.lock();
            cache.evict_locked(&mut guard, 0);
            guard.dirty
        };
        if dirty {
            cache.flush_index()?;
        }
        Ok(cache)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index.json")
    }

    fn flush_index(&self) -> Result<()> {
        let index = {
            let guard = self.lock();
            IndexFile {
                version: 1,
                seq: guard.seq,
                entries: guard.entries.clone(),
            }
        };
        let json = serde_json::to_vec(&index)?;
        let tmp = self.root.join("index.json.tmp");
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, self.index_path())?;
        let mut guard = self.lock();
        guard.dirty = false;
        Ok(())
    }

    /// Fetch a cached blob and mark it as recently used.
    pub fn get(&self, key: &str) -> Option<CachedBlob> {
        let (path, content_type) = {
            let guard = self.lock();
            let entry = guard.entries.get(key)?;
            let path = self.root.join(&entry.file);
            let content_type = entry.content_type.clone();
            (path, content_type)
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                let mut guard = self.lock();
                if let Some(entry) = guard.entries.remove(key) {
                    guard.total_bytes = guard.total_bytes.saturating_sub(entry.size);
                    guard.dirty = true;
                }
                drop(guard);
                let _ = self.flush_index();
                return None;
            }
        };
        {
            let mut guard = self.lock();
            guard.seq += 1;
            let seq = guard.seq;
            if let Some(entry) = guard.entries.get_mut(key) {
                entry.last_used = seq;
            }
        }
        Some(CachedBlob {
            key: key.to_string(),
            content_type,
            bytes,
        })
    }

    /// Look up metadata without reading the file.
    pub fn content_type(&self, key: &str) -> Option<String> {
        let guard = self.lock();
        guard.entries.get(key).map(|e| e.content_type.clone())
    }

    /// Insert or replace a blob. Oversized blobs are skipped (the cache keeps working).
    pub fn put(&self, key: &str, content_type: &str, bytes: &[u8]) -> Result<()> {
        let size = bytes.len() as u64;
        if self.max_bytes == 0 || size > self.max_bytes {
            return Ok(());
        }
        let file = format!("{}.{}", sha256_hex(key), extension_for(content_type));
        let path = self.root.join(&file);
        let tmp = self.root.join(format!("{file}.tmp"));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &path)?;

        let mut guard = self.lock();
        if let Some(old) = guard.entries.remove(key) {
            guard.total_bytes = guard.total_bytes.saturating_sub(old.size);
        }
        guard.seq += 1;
        let seq = guard.seq;
        guard.entries.insert(
            key.to_string(),
            Entry {
                file,
                size,
                content_type: content_type.to_string(),
                last_used: seq,
            },
        );
        guard.total_bytes += size;
        self.evict_locked(&mut guard, size);
        guard.dirty = true;
        drop(guard);
        self.flush_index()
    }

    /// Evict the least recently used entries until `total <= max_bytes`.
    /// `protect_size` is the size of the entry that was just inserted; it is
    /// not protected by key, but its fresh `last_used` keeps it at the end.
    fn evict_locked(&self, guard: &mut Inner, _protect_size: u64) {
        while guard.total_bytes > self.max_bytes && !guard.entries.is_empty() {
            let victim = guard
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, entry)| (key.clone(), entry.file.clone()));
            let Some((key, file)) = victim else { break };
            if let Some(entry) = guard.entries.remove(&key) {
                guard.total_bytes = guard.total_bytes.saturating_sub(entry.size);
                let _ = fs::remove_file(self.root.join(file));
                guard.dirty = true;
            }
        }
    }

    pub fn remove(&self, key: &str) -> Result<bool> {
        let removed = {
            let mut guard = self.lock();
            if let Some(entry) = guard.entries.remove(key) {
                guard.total_bytes = guard.total_bytes.saturating_sub(entry.size);
                guard.dirty = true;
                let _ = fs::remove_file(self.root.join(entry.file));
                true
            } else {
                false
            }
        };
        if removed {
            self.flush_index()?;
        }
        Ok(removed)
    }

    pub fn clear(&self) -> Result<()> {
        let files = {
            let mut guard = self.lock();
            let files: Vec<String> = guard.entries.values().map(|e| e.file.clone()).collect();
            guard.entries.clear();
            guard.total_bytes = 0;
            guard.dirty = true;
            files
        };
        for file in files {
            let _ = fs::remove_file(self.root.join(file));
        }
        self.flush_index()
    }

    pub fn stats(&self) -> CacheStats {
        let guard = self.lock();
        CacheStats {
            entries: guard.entries.len(),
            bytes: guard.total_bytes,
            max_bytes: self.max_bytes,
            root: self.root.to_string_lossy().to_string(),
        }
    }

    /// Remove stale non-index files (e.g. interrupted writes leave nothing, but
    /// orphans from older runs are cleaned here).
    pub fn purge_orphans(&self) -> Result<usize> {
        let known: std::collections::HashSet<String> = {
            let guard = self.lock();
            guard.entries.values().map(|e| e.file.clone()).collect()
        };
        let mut removed = 0;
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "index.json" || name == "index.json.tmp" || known.contains(&name) {
                continue;
            }
            if entry.path().is_file() && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

pub fn sha256_hex(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn extension_for(content_type: &str) -> &'static str {
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match mime.as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "application/json" => "json",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "video/mp4" => "mp4",
        _ => "bin",
    }
}

/// Build a stable cache key from parts, escaping the separator.
pub fn cache_key(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| part.replace('\u{1f}', " "))
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn cache(max_bytes: u64) -> (TempDir, DiskCache) {
        let dir = TempDir::new().unwrap();
        let cache = DiskCache::open(dir.path(), max_bytes).unwrap();
        (dir, cache)
    }

    #[test]
    fn put_get_roundtrip_and_stats() {
        let (_dir, cache) = cache(1024);
        cache.put("a", "image/png", b"hello").unwrap();
        let blob = cache.get("a").unwrap();
        assert_eq!(blob.bytes, b"hello");
        assert_eq!(blob.content_type, "image/png");
        let stats = cache.stats();
        assert_eq!(stats.entries, 1);
        assert_eq!(stats.bytes, 5);
        cache.remove("a").unwrap();
        assert!(cache.get("a").is_none());
        assert_eq!(cache.stats().entries, 0);
    }

    #[test]
    fn evicts_least_recently_used() {
        let (_dir, cache) = cache(9);
        cache.put("a", "application/json", b"1234").unwrap();
        cache.put("b", "application/json", b"5678").unwrap();
        // Touch "a" so "b" becomes the LRU entry.
        assert!(cache.get("a").is_some());
        cache.put("c", "application/json", b"90").unwrap();
        assert!(cache.get("a").is_some());
        assert!(cache.get("c").is_some());
        assert!(cache.get("b").is_none());
        assert_eq!(cache.stats().entries, 2);
        assert_eq!(cache.stats().bytes, 6);
    }

    #[test]
    fn skips_oversized_blobs() {
        let (_dir, cache) = cache(4);
        cache.put("big", "application/json", b"12345").unwrap();
        assert!(cache.get("big").is_none());
        assert_eq!(cache.stats().entries, 0);
    }

    #[test]
    fn persists_index_across_reopen() {
        let dir = TempDir::new().unwrap();
        {
            let cache = DiskCache::open(dir.path(), 1024).unwrap();
            cache.put("k1", "image/jpeg", b"abc").unwrap();
            cache.put("k2", "image/webp", b"defgh").unwrap();
        }
        let cache = DiskCache::open(dir.path(), 1024).unwrap();
        assert_eq!(cache.get("k1").unwrap().bytes, b"abc");
        assert_eq!(cache.get("k2").unwrap().content_type, "image/webp");
        assert_eq!(cache.stats().bytes, 8);
        // Shrinking the limit on reopen evicts least recently used entries.
        let small = DiskCache::open(dir.path(), 5).unwrap();
        assert_eq!(small.stats().entries, 1);
        assert!(small.stats().bytes <= 5);
        assert!(small.get("k2").is_some());
        assert!(small.get("k1").is_none());
    }

    #[test]
    fn drops_entries_with_missing_files() {
        let dir = TempDir::new().unwrap();
        let path;
        {
            let cache = DiskCache::open(dir.path(), 1024).unwrap();
            cache.put("k", "image/png", b"abc").unwrap();
            path = cache.root().join(format!("{}.png", sha256_hex("k")));
        }
        fs::remove_file(&path).unwrap();
        let cache = DiskCache::open(dir.path(), 1024).unwrap();
        assert_eq!(cache.stats().entries, 0);
        assert!(cache.get("k").is_none());
    }

    #[test]
    fn clear_and_orphans() {
        let (_dir, cache) = cache(1024);
        cache.put("a", "image/png", b"1").unwrap();
        cache.put("b", "image/png", b"2").unwrap();
        fs::write(cache.root().join("stray.bin"), b"x").unwrap();
        assert_eq!(cache.purge_orphans().unwrap(), 1);
        cache.clear().unwrap();
        assert_eq!(cache.stats().entries, 0);
        assert!(!cache.root().join("index.json").exists() || cache.get("a").is_none());
    }
}
