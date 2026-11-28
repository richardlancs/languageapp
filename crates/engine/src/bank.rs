//! In-memory item bank, built by the backend from the `items` table.

use std::collections::HashMap;

use clearspeak_domain::{Item, SkillId};
use uuid::Uuid;

/// Items indexed by ID and by skill. Immutable after construction.
#[derive(Debug, Clone, Default)]
pub struct ItemBank {
    items: Vec<Item>,
    by_id: HashMap<Uuid, usize>,
    by_skill: HashMap<SkillId, Vec<usize>>,
}

impl ItemBank {
    /// Index a list of items.
    pub fn new(items: Vec<Item>) -> Self {
        let mut by_id = HashMap::with_capacity(items.len());
        let mut by_skill: HashMap<SkillId, Vec<usize>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            by_id.insert(item.id, i);
            for s in &item.skills {
                by_skill.entry(s.clone()).or_default().push(i);
            }
        }
        Self {
            items,
            by_id,
            by_skill,
        }
    }

    /// All items, in load order.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// One item.
    pub fn get(&self, id: Uuid) -> Option<&Item> {
        self.by_id.get(&id).map(|&i| &self.items[i])
    }

    /// Items exercising a skill.
    pub fn for_skill(&self, skill: &SkillId) -> Vec<&Item> {
        self.by_skill
            .get(skill)
            .map(|ix| ix.iter().map(|&i| &self.items[i]).collect())
            .unwrap_or_default()
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
