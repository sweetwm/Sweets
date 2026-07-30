use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

pub(in crate::protocol) struct Export<S, I> {
    pub(in crate::protocol) parent: S,
    pub(in crate::protocol) importers: HashSet<I>,
    pub(in crate::protocol) relationships: HashMap<I, HashSet<S>>,
}

pub(in crate::protocol) struct Ledger<S, I> {
    exports: HashMap<String, Export<S, I>>,
}

impl<S, I> Default for Ledger<S, I> {
    fn default() -> Self {
        Self {
            exports: HashMap::new(),
        }
    }
}

impl<S, I> Ledger<S, I>
where
    S: Clone + Eq + Hash,
    I: Clone + Eq + Hash,
{
    pub(in crate::protocol) fn add_export(&mut self, handle: String, parent: S) {
        self.exports.insert(
            handle,
            Export {
                parent,
                importers: HashSet::new(),
                relationships: HashMap::new(),
            },
        );
    }

    pub(in crate::protocol) fn add_importer(&mut self, handle: &str, importer: I) -> bool {
        let Some(export) = self.exports.get_mut(handle) else {
            return false;
        };
        export.importers.insert(importer);
        true
    }

    pub(in crate::protocol) fn parent_for(&self, handle: &str, importer: &I) -> Option<S> {
        let export = self.exports.get(handle)?;
        export
            .importers
            .contains(importer)
            .then(|| export.parent.clone())
    }

    pub(in crate::protocol) fn add_relationship(
        &mut self,
        handle: &str,
        importer: &I,
        child: S,
    ) -> bool {
        let Some(export) = self.exports.get_mut(handle) else {
            return false;
        };
        if !export.importers.contains(importer) {
            return false;
        }
        export
            .relationships
            .entry(importer.clone())
            .or_default()
            .insert(child)
    }

    pub(in crate::protocol) fn remove_importer(
        &mut self,
        handle: &str,
        importer: &I,
    ) -> Option<(S, HashSet<S>)> {
        let export = self.exports.get_mut(handle)?;
        export.importers.remove(importer);
        Some((
            export.parent.clone(),
            export.relationships.remove(importer).unwrap_or_default(),
        ))
    }

    pub(in crate::protocol) fn revoke(&mut self, handle: &str) -> Option<Export<S, I>> {
        self.exports.remove(handle)
    }

    pub(in crate::protocol) fn revoke_parent(&mut self, parent: &S) -> Vec<Export<S, I>> {
        let handles = self
            .exports
            .iter()
            .filter(|(_, export)| export.parent == *parent)
            .map(|(handle, _)| handle.clone())
            .collect::<Vec<_>>();
        handles
            .iter()
            .filter_map(|handle| self.exports.remove(handle))
            .collect()
    }

    pub(in crate::protocol) fn forget_child(&mut self, child: &S) {
        for export in self.exports.values_mut() {
            export.relationships.retain(|_, relationships| {
                relationships.remove(child);
                !relationships.is_empty()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ledger;

    #[test]
    fn revocation_returns_every_importer_and_relationship() {
        let mut ledger = Ledger::default();
        ledger.add_export("handle".into(), 10);
        assert!(ledger.add_importer("handle", 1));
        assert!(ledger.add_importer("handle", 2));
        assert!(ledger.add_relationship("handle", &1, 11));
        assert!(ledger.add_relationship("handle", &2, 12));

        let export = ledger.revoke("handle").expect("live export");
        assert_eq!(export.importers.len(), 2);
        assert!(export.relationships[&1].contains(&11));
        assert!(export.relationships[&2].contains(&12));
    }

    #[test]
    fn one_importer_can_own_multiple_relationships_without_losing_another() {
        let mut ledger = Ledger::default();
        ledger.add_export("handle".into(), 10);
        assert!(ledger.add_importer("handle", 1));
        assert!(ledger.add_importer("handle", 2));
        assert!(ledger.add_relationship("handle", &1, 11));
        assert!(ledger.add_relationship("handle", &2, 12));
        assert!(ledger.add_relationship("handle", &1, 13));

        let export = ledger.revoke("handle").expect("live export");
        assert_eq!(export.relationships[&1].len(), 2);
        assert!(export.relationships[&1].contains(&11));
        assert!(export.relationships[&1].contains(&13));
        assert!(export.relationships[&2].contains(&12));
    }
}
