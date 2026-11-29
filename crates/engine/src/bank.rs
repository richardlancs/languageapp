//! In-memory item bank, built by the backend from the `items` table.

use std::collections::HashMap;

use clearspeak_domain::{Item, SkillId};
use uuid::Uuid;

/// Items indexed by ID and by skill. Immutable after construction.
#[derive(Debug, Clone, Default)]
pub struct ItemBank {
    items: Vec<Item>,
    by_id: HashMap<Uuid, usize>,
    by_content: HashMap<String, usize>,
    by_skill: HashMap<SkillId, Vec<usize>>,
    /// Distinct skills of the bank (dense index for the selector).
    skill_list: Vec<SkillId>,
    /// Per item: dense indices of its distinct skills.
    item_skills: Vec<Vec<usize>>,
    /// Per item: dense index of its target (primary, else first) skill.
    item_target: Vec<Option<usize>>,
}

impl ItemBank {
    /// Index a list of items.
    pub fn new(items: Vec<Item>) -> Self {
        let mut by_id = HashMap::with_capacity(items.len());
        let mut by_content = HashMap::with_capacity(items.len());
        let mut by_skill: HashMap<SkillId, Vec<usize>> = HashMap::new();
        let mut dense: HashMap<SkillId, usize> = HashMap::new();
        let mut skill_list: Vec<SkillId> = Vec::new();
        let mut intern = |s: &SkillId| -> usize {
            *dense.entry(s.clone()).or_insert_with(|| {
                skill_list.push(s.clone());
                skill_list.len() - 1
            })
        };
        let mut item_skills = Vec::with_capacity(items.len());
        let mut item_target = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            by_id.insert(item.id, i);
            by_content.entry(item.content_id.clone()).or_insert(i);
            let mut ks: Vec<usize> = Vec::new();
            for s in &item.skills {
                let k = intern(s);
                if !ks.contains(&k) {
                    ks.push(k);
                    by_skill.entry(s.clone()).or_default().push(i);
                }
            }
            item_target.push(
                item.primary_skill
                    .as_ref()
                    .or_else(|| item.skills.first())
                    .map(&mut intern),
            );
            item_skills.push(ks);
        }
        Self {
            items,
            by_id,
            by_content,
            by_skill,
            skill_list,
            item_skills,
            item_target,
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

    /// One item by its content-bank ID.
    pub fn by_content_id(&self, content_id: &str) -> Option<&Item> {
        self.by_content.get(content_id).map(|&i| &self.items[i])
    }

    /// Items exercising a skill.
    pub fn for_skill(&self, skill: &SkillId) -> Vec<&Item> {
        self.by_skill
            .get(skill)
            .map(|ix| ix.iter().map(|&i| &self.items[i]).collect())
            .unwrap_or_default()
    }

    /// Distinct skills named by the bank's items (dense order).
    pub(crate) fn skill_list(&self) -> &[SkillId] {
        &self.skill_list
    }

    /// Dense skill indices of item `i` (distinct, in item order).
    pub(crate) fn item_skill_ix(&self, i: usize) -> &[usize] {
        &self.item_skills[i]
    }

    /// Dense index of item `i`'s target skill.
    pub(crate) fn item_target_ix(&self, i: usize) -> Option<usize> {
        self.item_target[i]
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
