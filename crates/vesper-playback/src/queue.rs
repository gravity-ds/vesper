use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

static NEXT_UID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub uid: String,
    pub item_id: String,
    #[serde(default)]
    pub media_source_id: Option<String>,
    #[serde(default)]
    pub play_session_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub item_type: String,
    #[serde(default)]
    pub duration_ticks: i64,
    #[serde(default)]
    pub is_audio: bool,
    /// Never serialized to the WebView/remote snapshots: it contains the Jellyfin token.
    #[serde(default, skip_serializing)]
    pub stream_url: Option<String>,
    #[serde(default)]
    pub image_item_id: Option<String>,
    #[serde(default)]
    pub image_tag: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub artists: Option<String>,
}

impl QueueItem {
    pub fn new(item_id: impl Into<String>, title: impl Into<String>) -> Self {
        let n = NEXT_UID.fetch_add(1, Ordering::Relaxed);
        Self {
            uid: format!("q{n}"),
            item_id: item_id.into(),
            title: title.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    items: Vec<QueueItem>,
    index: Option<usize>,
    repeat: RepeatMode,
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_items(&mut self, items: Vec<QueueItem>, start_index: usize) {
        self.items = items;
        self.index = if self.items.is_empty() {
            None
        } else {
            Some(start_index.min(self.items.len() - 1))
        };
    }

    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn index(&self) -> Option<usize> {
        self.index
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.index.and_then(|i| self.items.get(i))
    }

    pub fn current_mut(&mut self) -> Option<&mut QueueItem> {
        let index = self.index?;
        self.items.get_mut(index)
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn set_index(&mut self, index: usize) -> Option<&QueueItem> {
        if index < self.items.len() {
            self.index = Some(index);
            self.items.get(index)
        } else {
            None
        }
    }

    pub fn item_mut(&mut self, index: usize) -> Option<&mut QueueItem> {
        self.items.get_mut(index)
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.index = None;
    }

    /// Next index when the current track ended on its own.
    pub fn advance(&mut self) -> Option<&QueueItem> {
        let current = self.index?;
        if self.items.is_empty() {
            return None;
        }
        let next = match self.repeat {
            RepeatMode::One => current,
            RepeatMode::All => (current + 1) % self.items.len(),
            RepeatMode::Off => {
                if current + 1 < self.items.len() {
                    current + 1
                } else {
                    self.index = None;
                    return None;
                }
            }
        };
        self.index = Some(next);
        self.items.get(next)
    }

    /// Next index requested explicitly by the user (repeat-one behaves like repeat-all).
    pub fn next_manual(&mut self) -> Option<&QueueItem> {
        let current = self.index?;
        if self.items.is_empty() {
            return None;
        }
        let next = if current + 1 < self.items.len() {
            current + 1
        } else if self.repeat != RepeatMode::Off {
            0
        } else {
            return None;
        };
        self.index = Some(next);
        self.items.get(next)
    }

    /// Previous index (wraps only when repeating).
    pub fn previous_manual(&mut self) -> Option<&QueueItem> {
        let current = self.index?;
        if self.items.is_empty() {
            return None;
        }
        let prev = if current > 0 {
            current - 1
        } else if self.repeat != RepeatMode::Off {
            self.items.len() - 1
        } else {
            return None;
        };
        self.index = Some(prev);
        self.items.get(prev)
    }

    pub fn append(&mut self, items: impl IntoIterator<Item = QueueItem>) {
        self.items.extend(items);
        if self.index.is_none() && !self.items.is_empty() {
            self.index = Some(0);
        }
    }

    pub fn insert_next(&mut self, items: impl IntoIterator<Item = QueueItem>) {
        let insert_at = self.index.map(|i| i + 1).unwrap_or(0);
        let tail = self.items.split_off(insert_at);
        self.items.extend(items);
        self.items.extend(tail);
        if self.index.is_none() && !self.items.is_empty() {
            self.index = Some(0);
        }
    }

    /// Remove by queue uid. Keeps the current item selected when possible.
    pub fn remove(&mut self, uid: &str) -> bool {
        let Some(pos) = self.items.iter().position(|i| i.uid == uid) else {
            return false;
        };
        self.items.remove(pos);
        self.index = match self.index {
            None => None,
            Some(_) if self.items.is_empty() => None,
            Some(cur) if pos < cur => Some(cur - 1),
            Some(cur) if pos == cur => Some(cur.min(self.items.len() - 1)),
            Some(cur) => Some(cur),
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<QueueItem> {
        (0..n).map(|i| QueueItem::new(format!("id{i}"), format!("Track {i}"))).collect()
    }

    #[test]
    fn advances_until_end_with_repeat_off() {
        let mut q = Queue::new();
        q.set_items(items(3), 0);
        assert_eq!(q.current().unwrap().item_id, "id0");
        assert_eq!(q.advance().unwrap().item_id, "id1");
        assert_eq!(q.advance().unwrap().item_id, "id2");
        assert!(q.advance().is_none());
        assert_eq!(q.index(), None);
    }

    #[test]
    fn repeat_one_and_all() {
        let mut q = Queue::new();
        q.set_items(items(2), 1);
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.advance().unwrap().item_id, "id1");
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.advance().unwrap().item_id, "id0");

        let mut q2 = Queue::new();
        q2.set_items(items(2), 0);
        assert!(q2.previous_manual().is_none());
        q2.set_repeat(RepeatMode::All);
        assert_eq!(q2.previous_manual().unwrap().item_id, "id1");
        assert_eq!(q2.next_manual().unwrap().item_id, "id0");
    }

    #[test]
    fn queue_and_insert_next() {
        let mut q = Queue::new();
        q.set_items(items(2), 0);
        q.append(vec![QueueItem::new("id2", "Track 2")]);
        assert_eq!(q.len(), 3);
        q.insert_next(vec![QueueItem::new("nx", "Next up")]);
        assert_eq!(q.items()[1].item_id, "nx");
        assert_eq!(q.current().unwrap().item_id, "id0");
        q.advance();
        assert_eq!(q.current().unwrap().item_id, "nx");
    }

    #[test]
    fn remove_keeps_current_pointing_at_same_or_neighbour() {
        let mut q = Queue::new();
        q.set_items(items(3), 1);
        let first_uid = q.items()[0].uid.clone();
        assert!(q.remove(&first_uid));
        assert_eq!(q.index(), Some(0));
        assert_eq!(q.current().unwrap().item_id, "id1");

        let uid = q.current().unwrap().uid.clone();
        assert!(q.remove(&uid));
        assert_eq!(q.current().unwrap().item_id, "id2");
        assert!(!q.remove("missing"));
    }
}
